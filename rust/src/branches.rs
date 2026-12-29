//! Choosing another branch, making one, and Git's state for the app.

use crate::db::{Db, Failure};
use crate::files::git;
use crate::paths;
use crate::registry::{Call, Registry};
use crate::review::{exists, line, run};
use crate::rpc::failed;
use crate::workspaces;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::watch;

const MAX_LIST: usize = 16 * 1024 * 1024;
const DEFAULT_LIMIT: usize = 100;

/// Moves when this server changed a repository, so that open windows look at once.
pub struct Changed(watch::Sender<u64>);

impl Changed {
    pub fn tell(&self) {
        self.0.send_modify(|count| *count += 1);
    }

    pub fn watch(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Changed(watch::Sender::new(0))));
    let (read, write) = ("orchestration:read", "source-control:write");
    registry.method("vcs.listRefs", read, |call| async move {
        let cwd = paths::from_client(&call.text("cwd"));
        Ok(Ok(list(&cwd, &call.payload).await?.to_string()))
    });
    registry.lasting("vcs.switchRef", write, |call| async move {
        let name = call.text("refName");
        let done = change(&call, "switchRef", async |cwd| switch(cwd, &name).await).await;
        Ok(done.map(|name| json!({ "refName": name }).to_string()))
    });
    registry.lasting("vcs.createRef", write, |call| async move {
        let (name, go) = (call.text("refName"), call.payload["switchRef"] == true);
        let make = async |cwd: &Path| {
            let made = run(cwd, None, &["branch", "--", &name], None, 0).await?;
            if !made.ok {
                return Err("git branch create failed".into());
            }
            if go {
                switch(cwd, &name).await
            } else {
                Ok(None)
            }
        };
        let operation = if go { "createRef" } else { "createRef only" };
        let done = change(&call, operation, make).await;
        Ok(done.map(|_| json!({ "refName": name }).to_string()))
    });
    registry.lasting("vcs.init", write, |call| async move {
        let done = change(&call, "initRepo only", async |cwd| {
            let made = run(cwd, None, &["init"], None, 0).await?;
            if made.ok {
                Ok(())
            } else {
                Err("git init failed".into())
            }
        });
        Ok(done.await.map(|()| "null".to_owned()))
    });
    registry.method("vcs.refreshStatus", read, |call| async move {
        let mut status = match crate::review::status(&call.app, &call.text("cwd")).await {
            Ok(status) => status,
            Err(cause) => return Ok(Err(cause)),
        };
        call.app.shared::<Changed>().tell();
        if call.payload["omitResult"] == true {
            return Ok(Ok(json!({ "omitted": true }).to_string()));
        }
        // Remotes are not asked, so there is nothing to say about them.
        for name in ["aheadCount", "behindCount", "aheadOfDefaultCount"] {
            status[name] = 0.into();
        }
        status["hasUpstream"] = false.into();
        status["pr"] = Value::Null;
        Ok(Ok(status.to_string()))
    });
    registry.method("vcs.refreshBranch", read, |call| async move {
        call.app.shared::<Changed>().tell();
        Ok(Ok("null".into()))
    });
}

/// Why Git refused, in words that a person can act on.
type Refused = std::borrow::Cow<'static, str>;

/// Runs something that changes a repository of a known project, and tells the open windows.
pub async fn change<T>(
    call: &Call,
    operation: &str,
    work: impl AsyncFnOnce(&Path) -> Result<T, Failure>,
) -> Result<T, Value> {
    let cwd = call.text("cwd");
    let (name, only) = match operation.strip_suffix(" only") {
        Some(name) => (name, true),
        None => (operation, false),
    };
    let refused = |detail: &str| {
        failed(json!({
            "_tag": "GitCommandError", "operation": format!("GitVcsDriver.{name}"),
            "command": "git", "cwd": cwd, "detail": detail,
            "message": format!("Git command failed in GitVcsDriver.{name} ({cwd}): {detail}"),
        }))
    };
    if !workspaces::knows(&call.app, &cwd).await {
        return Err(refused("This folder is not in a project."));
    }
    let folder = paths::from_client(&cwd);
    let root = line(&folder, &["rev-parse", "--show-toplevel"]).await;
    if root.is_none() && name != "initRepo" {
        return Err(refused("This folder is not a Git repository."));
    }
    // Files of this folder may be going back right now.
    let place = root.as_ref().map_or(folder.as_path(), Path::new);
    let _beside = crate::reservations::beside(place).await;
    if let (Some(root), false) = (&root, only) {
        match busy(&call.app.db, &folder, Path::new(root)).await {
            Ok(names) if names.is_empty() => {}
            Ok(names) => return Err(refused(&say_busy(&names))),
            Err(error) => return Err(refused(&error.to_string())),
        }
    }
    let result = work(&folder).await;
    call.app.shared::<Changed>().tell();
    result.map_err(|error| refused(&error.to_string()))
}

/// A thread with a run that is not over, and the folders it can work in.
struct Working {
    title: String,
    worktree: Option<PathBuf>,
    /// The folder of its project, and those that belong to it as well.
    project: Vec<PathBuf>,
}

fn working(connection: &Connection) -> Result<Vec<Working>, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT DISTINCT thread.thread_id, json_extract(thread.payload_json, '$.title'),
                json_extract(thread.payload_json, '$.worktreePath'), project.workspace_root,
                project.tracked_folders_json
         FROM orchestration_v2_projection_runs run
         JOIN orchestration_v2_projection_threads thread USING (thread_id)
         LEFT JOIN projection_projects project ON project.project_id = thread.project_id
         WHERE run.status IN ('preparing', 'starting', 'running', 'waiting')
           AND thread.deleted_at IS NULL",
    )?;
    let rows = query.query_map([], |row| {
        let text = |at: usize| row.get::<_, Option<String>>(at);
        let tracked: Value = text(4)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let tracked = tracked.as_array().into_iter().flatten();
        let tracked = tracked.filter_map(|folder| folder["path"].as_str());
        let root = text(3)?;
        Ok(Working {
            title: text(1)?.unwrap_or_default(),
            worktree: text(2)?.map(|path| paths::from_client(&path)),
            project: root
                .as_deref()
                .into_iter()
                .chain(tracked)
                .map(paths::from_client)
                .collect(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The place of a folder after links. One on another computer stays as written, because Windows
/// signs in there as soon as it looks.
fn place(folder: &Path) -> PathBuf {
    let folder = paths::tidy(folder);
    if paths::is_network(&folder.to_string_lossy()) {
        return folder;
    }
    paths::real(&folder).unwrap_or(folder)
}

/// Where the project is in a task folder: a folder with a worktree of each of its repositories. A
/// thread that works there names only this place, whichever of the repositories it uses.
fn task_project(connection: &Connection, checkout: &Path) -> Result<Option<PathBuf>, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT root, real_root, project_path FROM task_folders ORDER BY length(root) DESC",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let holds = |at| Ok::<_, Failure>(checkout.starts_with(row.get::<_, String>(at)?));
        if holds(0)? || holds(1)? {
            return Ok(Some(PathBuf::from(row.get::<_, String>(2)?)));
        }
    }
    Ok(None)
}

/// Whether a folder has a history of its own. A worktree or a submodule belongs to another
/// repository, and says so in a file `.git`. Such a file can also just lead to the history.
async fn owns_history(repository: &Path) -> bool {
    let git = repository.join(".git");
    if git.is_dir() {
        return true;
    }
    let small = std::fs::metadata(&git).is_ok_and(|file| file.len() <= 1024 * 1024);
    let text = std::fs::read_to_string(&git).unwrap_or_default();
    let Some(target) = text.trim_end().strip_prefix("gitdir:").filter(|_| small) else {
        return false;
    };
    let target = repository.join(target.trim());
    let is_whole = !target.join("commondir").exists()
        && target.join("HEAD").is_file()
        && target.join("objects").is_dir()
        && target.join("refs").is_dir();
    let outer = ["rev-parse", "--show-superproject-working-tree"];
    is_whole && line(repository, &outer).await.is_none()
}

/// The folders in the first `.code-workspace` file of a project that can be read.
fn listed(project: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(project).into_iter().flatten().flatten();
    let mut files: Vec<_> = entries
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(".code-workspace") && path.is_file())
        .collect();
    files.sort();
    let known = files.iter().find_map(|file| {
        let text = std::fs::read_to_string(file).ok()?;
        crate::settings::lenient(&text)?["folders"]
            .as_array()
            .cloned()
    });
    let known = known.into_iter().flatten();
    known
        .filter_map(|folder| folder["path"].as_str().map(|path| project.join(path)))
        .map(|folder| place(&folder))
        .collect()
}

/// Whether a repository is one that the original finds in a project by itself: directly in its
/// folder, in a plain folder there, or anywhere in it when a workspace file lists it.
async fn is_part(project: &Path, repository: &Path) -> bool {
    let Ok(below) = repository.strip_prefix(project) else {
        return false;
    };
    let names: Vec<_> = below.iter().map(|name| name.to_string_lossy()).collect();
    let has_git = |folder: &Path| folder.join(".git").exists();
    let found = match &names[..] {
        [name] => name != "node_modules",
        [first, second] => {
            [first, second]
                .iter()
                .all(|name| !name.starts_with('.') && *name != "node_modules")
                && !has_git(&project.join(&**first))
        }
        _ => false,
    };
    let found = found && !(names[0] == "deps" && project.join("mix.exs").exists());
    if names.is_empty() || !(found || listed(project).iter().any(|folder| folder == repository)) {
        return false;
    }
    if !owns_history(repository).await {
        return false;
    }
    let settings = std::fs::read(project.join("slop.json"))
        .or_else(|_| std::fs::read(project.join("t3.json")))
        .unwrap_or_default();
    let settings: Value = serde_json::from_slice(&settings).unwrap_or_default();
    let left_out = settings["ignoreRepositories"].as_array();
    !left_out
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|name| repository.starts_with(place(&project.join(name))))
}

/// Titles of threads that work in this checkout now. Another branch would change their files.
async fn busy(db: &Db, cwd: &Path, root: &Path) -> Result<Vec<String>, Failure> {
    let (cwd, root) = (place(cwd), place(root));
    let checkout = root.clone();
    let (threads, task) = db
        .read(move |connection| Ok((working(connection)?, task_project(connection, &checkout)?)))
        .await?;
    let task = task.map(|folder| place(&folder));
    let mut names = Vec::new();
    for thread in threads {
        let folders = match thread.worktree {
            Some(worktree) => {
                let worktree = place(&worktree);
                if task.as_ref() == Some(&worktree) {
                    names.push(thread.title);
                    continue;
                }
                vec![worktree]
            }
            None => {
                let folders: Vec<_> = thread.project.iter().map(|folder| place(folder)).collect();
                if let Some(project) = folders.first()
                    && is_part(project, &root).await
                {
                    names.push(thread.title);
                    continue;
                }
                folders
            }
        };
        for folder in folders {
            let same = folder == root || folder == cwd;
            // A folder inside the checkout shares it, unless it has a repository of its own.
            let inside = !same && folder.starts_with(&root) && {
                let top = line(&folder, &["rev-parse", "--show-toplevel"]).await;
                top.is_some_and(|top| place(Path::new(&top)) == root)
            };
            if same || inside {
                names.push(thread.title);
                break;
            }
        }
    }
    Ok(names)
}

fn say_busy(titles: &[String]) -> String {
    let quoted: Vec<_> = titles.iter().map(|title| format!("'{title}'")).collect();
    let names = if quoted.len() <= 2 {
        quoted.join(" and ")
    } else {
        format!("{} and {} more", quoted[..2].join(", "), quoted.len() - 2)
    };
    let (are, them) = if titles.len() == 1 {
        ("is", "it")
    } else {
        ("are", "them")
    };
    format!(
        "{names} {are} still working in this checkout. Wait for {them} to finish, or use a worktree for a separate branch."
    )
}

fn why_not(error: &str) -> Refused {
    let has = |start: &str| error.lines().any(|line| line.starts_with(start));
    let reason = if has("error: Your local changes to the following files would be overwritten") {
        "Your local changes would be overwritten by switching branches. Commit, stash, or discard them, then switch again."
    } else if has("error: The following untracked working tree files would be")
        || has("error: Updating the following directories would lose untracked files in them")
    {
        "Untracked files would be overwritten by switching branches. Commit, move, or delete them, then switch again."
    } else if has("error: you need to resolve your current index first") {
        "There are unresolved conflicts. Resolve them and finish any merge, rebase, or similar operation in progress, or abort it, then switch again."
    } else if error.contains(".lock': File exists") {
        "Another Git operation or a stale lock is blocking the switch. Wait for Git to finish, or check the repository on the server, then switch again."
    } else if error.contains("already checked out at") || error.contains("already used by worktree")
    {
        "This branch is already checked out in another worktree. Use that worktree, switch its branch, or remove it first."
    } else {
        "git checkout failed"
    };
    reason.into()
}

/// The remote and the branch in `origin/feature/x`. A remote's own name can have a slash.
fn split_remote<'a>(name: &'a str, remotes: &[&str]) -> Option<(String, &'a str)> {
    let fits = |remote: &&&str| {
        name.strip_prefix(**remote)
            .is_some_and(|rest| rest.len() > 1 && rest.starts_with('/'))
    };
    let remote = remotes
        .iter()
        .filter(fits)
        .max_by_key(|remote| remote.len())?;
    Some(((*remote).to_owned(), &name[remote.len() + 1..]))
}

/// Changes to a branch. For a remote's branch that is the local one which follows it, made first
/// when there is none.
pub async fn switch(cwd: &Path, name: &str) -> Result<Option<String>, Failure> {
    // `git checkout -` is the branch before; anything else with a dash would be an option.
    if name.starts_with('-') && name != "-" {
        return Err("Ref names cannot start with '-'.".into());
    }
    let remote = format!("refs/remotes/{name}");
    let is_local = exists(cwd, &format!("refs/heads/{name}")).await;
    let mut wanted = name.to_owned();
    if !is_local && exists(cwd, &remote).await {
        let args = [
            "for-each-ref",
            "--format=%(refname:lstrip=2)%09%(upstream)",
            "refs/heads",
        ];
        let locals = run(cwd, None, &args, None, MAX_LIST).await?.text;
        let follows = locals
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(_, upstream)| *upstream == remote);
        wanted = match follows {
            Some((local, _)) => local.to_owned(),
            None => {
                let remotes = run(cwd, None, &["remote"], None, MAX_LIST).await?.text;
                let remotes: Vec<_> = remotes.lines().collect();
                let own = split_remote(name, &remotes).map_or_else(
                    || name.split_once('/').map_or(name, |(_, branch)| branch),
                    |(_, branch)| branch,
                );
                if own.starts_with('-') {
                    return Err("Ref names cannot start with '-'.".into());
                }
                if exists(cwd, &format!("refs/heads/{own}")).await {
                    // Another branch has this name, and Git says so.
                    return Err("git checkout failed".into());
                }
                let args = ["branch", "--track", "--", own, &remote];
                if !run(cwd, None, &args, None, 0).await?.ok {
                    return Err("git branch create failed".into());
                }
                own.to_owned()
            }
        };
    }
    // The `--` keeps a name that is gone from being taken for a file, which would undo its changes.
    // Nothing stops this once it has started: half a checkout is worse than a slow one.
    let mut command = git(cwd);
    command
        .kill_on_drop(false)
        .args(["checkout", &wanted, "--"]);
    let output = command.env("LC_ALL", "C").output().await?;
    if !output.status.success() {
        return Err(why_not(&String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(line(cwd, &["branch", "--show-current"]).await)
}

/// Which folder has each branch checked out.
async fn worktree_branches(cwd: &Path) -> Vec<(String, PathBuf)> {
    let args = ["worktree", "list", "--porcelain"];
    let Ok(output) = run(cwd, None, &args, None, MAX_LIST).await else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for block in output.text.replace("\r\n", "\n").split("\n\n") {
        let field = |name: &str| block.lines().find_map(|line| line.strip_prefix(name));
        let gone = block.lines().any(|line| line.starts_with("prunable"));
        if let (Some(folder), Some(branch), false) =
            (field("worktree "), field("branch refs/heads/"), gone)
        {
            found.push((branch.to_owned(), PathBuf::from(folder)));
        }
    }
    found
}

/// The branch that a rebase or a bisect holds while no branch is checked out.
fn held_branch(git_folder: &Path) -> Option<String> {
    let read = |name: &str| {
        Some(
            std::fs::read_to_string(git_folder.join(name))
                .ok()?
                .trim()
                .to_owned(),
        )
    };
    for state in ["rebase-merge", "rebase-apply"] {
        let head = read(&format!("{state}/head-name"));
        if let Some(name) = head
            .as_deref()
            .and_then(|head| head.strip_prefix("refs/heads/"))
        {
            return Some(name.to_owned());
        }
    }
    read("BISECT_START").filter(|name| !name.is_empty())
}

async fn list(cwd: &Path, input: &Value) -> Result<Value, Failure> {
    let args = [
        "rev-parse",
        "--show-toplevel",
        "--absolute-git-dir",
        "--show-prefix",
    ];
    let Some(places) = line(cwd, &args).await else {
        return Ok(json!({
            "isRepo": false, "hasPrimaryRemote": false, "nextCursor": null, "refs": [],
            "totalCount": 0,
        }));
    };
    let mut places = places.lines();
    let root = PathBuf::from(places.next().unwrap_or_default());
    let git_folder = PathBuf::from(places.next().unwrap_or_default());
    let at_root = places.next().unwrap_or_default().is_empty();
    let args = [
        "for-each-ref",
        "--format=%(refname)%09%(committerdate:unix)%09%(symref)%09%(upstream)",
        "refs/heads",
        "refs/remotes",
    ];
    let (all, remotes, current, worktrees) = tokio::join!(
        run(cwd, None, &args, None, MAX_LIST),
        run(cwd, None, &["remote"], None, MAX_LIST),
        line(cwd, &["symbolic-ref", "--short", "-q", "HEAD"]),
        worktree_branches(cwd),
    );
    let (all, remotes) = (all?, remotes?.text);
    if !all.ok {
        return Err("Git could not list the branches".into());
    }
    let remotes: Vec<_> = remotes.lines().filter(|name| !name.is_empty()).collect();
    let main_remote = if remotes.contains(&"origin") {
        "origin"
    } else {
        remotes.first().copied().unwrap_or("origin")
    };
    let lines: Vec<Vec<&str>> = all
        .text
        .lines()
        .map(|line| line.split('\t').collect())
        .collect();
    let head = format!("refs/remotes/{main_remote}/HEAD");
    let default = lines
        .iter()
        .find(|fields| fields[0] == head)
        .and_then(|fields| {
            fields
                .get(2)?
                .strip_prefix(&format!("refs/remotes/{main_remote}/"))
        });
    let held = if current.is_none() {
        held_branch(&git_folder)
    } else {
        None
    };
    let here = |name: &str| Some(name) == current.as_deref() || Some(name) == held.as_deref();
    let (mut locals, mut others) = (Vec::new(), Vec::new());
    for fields in &lines {
        let [full, date, target, upstream] = fields[..] else {
            continue;
        };
        if !target.is_empty() {
            continue;
        }
        let date: i64 = date.parse().unwrap_or(0);
        if let Some(name) = full.strip_prefix("refs/heads/") {
            let folder = worktrees.iter().find(|(branch, _)| branch == name);
            let folder = folder
                .map(|(_, folder)| folder)
                .filter(|folder| **folder != root);
            let mut branch = json!({
                "name": name, "current": Some(name) == current.as_deref(), "isRemote": false,
                "isDefault": Some(name) == default,
                "worktreePath": if here(name) { Some(&root) } else { folder },
            });
            if !upstream.is_empty() {
                branch["upstreamRef"] = upstream.into();
            }
            locals.push((date, name, branch));
        } else if let Some(name) = full.strip_prefix("refs/remotes/") {
            let remote = split_remote(name, &remotes);
            let is_default = remote
                .as_ref()
                .is_some_and(|(remote, branch)| remote == main_remote && Some(*branch) == default);
            let mut branch = json!({
                "name": name, "current": false, "isRemote": true, "isDefault": is_default,
                "worktreePath": null,
            });
            if let Some((remote, _)) = &remote {
                branch["remoteName"] = remote.as_str().into();
            }
            others.push((date, name, branch));
        }
    }
    for list in [&mut locals, &mut others] {
        list.sort_by(|one, other| (other.0, one.1).cmp(&(one.0, other.1)));
    }
    let kind = input["refKind"].as_str().unwrap_or("all");
    let has_local = |name: &str| locals.iter().any(|(_, local, _)| *local == name);
    // The branch of `origin` that a local one stands for is not listed twice.
    let hidden = |name: &str| {
        let own = name.strip_prefix("origin/");
        input["includeMatchingRemoteRefs"] != true
            && ((kind != "remote" && has_local(name)) || own.is_some_and(has_local))
    };
    let mut groups: [Vec<&Value>; 5] = Default::default();
    if kind != "remote" {
        for (_, _, branch) in &locals {
            let is = |name: &str| branch[name] == true;
            groups[if is("current") {
                0
            } else if is("isDefault") {
                1
            } else {
                3
            }]
            .push(branch);
        }
    }
    if kind != "local" {
        for (_, _, branch) in others.iter().filter(|(_, name, _)| !hidden(name)) {
            groups[if branch["isDefault"] == true { 2 } else { 4 }].push(branch);
        }
    }
    let query = input["query"].as_str().unwrap_or_default().to_lowercase();
    let found: Vec<_> = groups
        .into_iter()
        .flatten()
        .filter(|branch| {
            branch["name"]
                .as_str()
                .is_some_and(|name| name.to_lowercase().contains(&query))
        })
        .collect();
    let number = |name: &str| {
        input[name]
            .as_u64()
            .and_then(|number| usize::try_from(number).ok())
    };
    let start = number("cursor").unwrap_or(0).min(found.len());
    let end = start
        .saturating_add(number("limit").unwrap_or(DEFAULT_LIMIT))
        .min(found.len());
    Ok(json!({
        "isAtRepositoryRoot": at_root, "isRepo": true, "hasPrimaryRemote": !remotes.is_empty(),
        "refs": found[start..end], "totalCount": found.len(),
        "nextCursor": (end < found.len()).then_some(end),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_and_switches_without_losing_work() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        let (far, near) = (base.join("far"), base.join("near"));
        std::fs::create_dir_all(&far).unwrap();
        let git = async |cwd: &Path, args: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            let args = [&identity, args].concat();
            assert!(
                run(cwd, None, &args, None, 10_000).await.unwrap().ok,
                "{args:?}"
            );
        };
        git(&far, &["init", "-q", "-b", "main"]).await;
        std::fs::write(far.join("a.txt"), "one\n").unwrap();
        git(&far, &["add", "."]).await;
        git(&far, &["commit", "-qm", "first"]).await;
        git(&far, &["checkout", "-qb", "work/x"]).await;
        std::fs::write(far.join("a.txt"), "two\n").unwrap();
        git(&far, &["commit", "-qam", "second"]).await;
        git(&far, &["checkout", "-q", "main"]).await;
        git(&base, &["clone", "-q", "far", "near"]).await;

        let names = async |input: Value| {
            let found = list(&near, &input).await.unwrap();
            let refs = found["refs"].as_array().unwrap().clone();
            refs.iter()
                .map(|one| one["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(json!({})).await, ["main", "origin/work/x"]);
        assert_eq!(names(json!({ "refKind": "local" })).await, ["main"]);
        let all = json!({ "includeMatchingRemoteRefs": true });
        assert_eq!(names(all).await, ["main", "origin/main", "origin/work/x"]);
        assert_eq!(names(json!({ "query": "WORK" })).await, ["origin/work/x"]);

        // An own change that the other branch would replace stays.
        std::fs::write(near.join("a.txt"), "mine\n").unwrap();
        let error = switch(&near, "origin/work/x")
            .await
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("Your local changes would be overwritten"),
            "{error}"
        );
        assert_eq!(
            std::fs::read_to_string(near.join("a.txt")).unwrap(),
            "mine\n"
        );
        // A file's name is not a branch, so the file keeps its changes.
        assert!(switch(&near, "a.txt").await.is_err());
        assert_eq!(
            std::fs::read_to_string(near.join("a.txt")).unwrap(),
            "mine\n"
        );
        for option in ["--detach", "-f", "--orphan=x"] {
            assert!(
                switch(&near, option)
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("cannot start")
            );
        }
        std::fs::write(near.join("a.txt"), "one\n").unwrap();
        let now = switch(&near, "origin/work/x").await.unwrap();
        assert_eq!(now.as_deref(), Some("work/x"));
        assert_eq!(names(json!({})).await, ["work/x", "main"]);
        assert_eq!(
            switch(&near, "origin/main").await.unwrap().as_deref(),
            Some("main")
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[tokio::test]
    async fn knows_which_threads_share_a_checkout() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        let data = base.join("data");
        for folder in [
            "group/api/src",
            "group/wrap/web",
            "group/deep/a/b",
            "tasks/one/api",
            "tasks/one/app",
            "alone",
            "extra",
            "data",
        ] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        let base = paths::real(&base).unwrap();
        for repository in [
            "group/api",
            "group/wrap/web",
            "group/deep/a/b",
            "tasks/one/api",
            "alone",
            "extra",
        ] {
            let made = run(&base.join(repository), None, &["init", "-q"], None, 0).await;
            assert!(made.unwrap().ok);
        }
        crate::home::prepare(&data).unwrap();
        let db = Db::open(&data).unwrap();
        let folder = |name: &str| base.join(name).to_string_lossy().into_owned();
        let projects = [
            ("group", folder("group"), json!([])),
            (
                "alone",
                folder("alone"),
                json!([{ "path": folder("extra") }]),
            ),
            ("inside", folder("group/api/src"), json!([])),
        ];
        let threads = [
            ("in the group", "group", None, "running"),
            (
                "in a task",
                "group",
                Some(folder("tasks/one/app")),
                "waiting",
            ),
            ("over", "alone", None, "completed"),
            ("alone", "alone", None, "running"),
            ("in a folder of it", "inside", None, "starting"),
        ];
        let task = (folder("tasks/one"), folder("tasks/one/app"));
        db.write(move |tx| {
            for (id, root, tracked) in projects {
                tx.execute(
                    "INSERT INTO projection_projects (project_id, title, workspace_root,
                       scripts_json, tracked_folders_json, created_at, updated_at)
                     VALUES (?1, ?1, ?2, '[]', ?3, 'a', 'a')",
                    [id, &root, &tracked.to_string()],
                )?;
            }
            for (title, project, worktree, status) in threads {
                let about = json!({ "title": title, "worktreePath": worktree }).to_string();
                tx.execute(
                    "INSERT INTO orchestration_v2_projection_threads (thread_id, project_id, title,
                       default_provider, runtime_mode, interaction_mode, created_at, updated_at,
                       payload_json)
                     VALUES (?1, ?2, ?1, '', '', '', 'a', 'a', ?3)",
                    [title, project, &about],
                )?;
                tx.execute(
                    "INSERT INTO orchestration_v2_projection_runs (run_id, thread_id, ordinal,
                       provider, status, requested_at, payload_json)
                     VALUES (?1, ?1, 1, '', ?2, 'a', '{}')",
                    [title, status],
                )?;
            }
            tx.execute(
                "INSERT INTO task_folders (root, real_root, project_id, project_root, anchor,
                   project_path, project_is_worktree, created_at)
                 VALUES (?1, ?1, 'group', '', '', ?2, 0, 'a')",
                [task.0, task.1],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let who = async |name: &str| {
            let root = base.join(name);
            let mut names = busy(&db, &root, &root).await.unwrap();
            names.sort();
            names
        };
        assert_eq!(
            who("group/api").await,
            ["in a folder of it", "in the group"]
        );
        assert_eq!(who("group/wrap/web").await, ["in the group"]);
        assert!(who("group/deep/a/b").await.is_empty());
        assert_eq!(who("tasks/one/api").await, ["in a task"]);
        assert_eq!(who("alone").await, ["alone"]);
        assert_eq!(who("extra").await, ["alone"]);
        // A workspace file lists the deep one, and a `.git` file can lead to a history elsewhere.
        std::fs::write(base.join("group/a.code-workspace"), "{ broken").unwrap();
        let file = r#"{ "folders": [{ "path": "deep/a/b" }, { "path": "../extra" }], /* all */ }"#;
        std::fs::write(base.join("group/b.code-workspace"), file).unwrap();
        assert_eq!(who("group/deep/a/b").await, ["in the group"]);
        assert_eq!(who("extra").await, ["alone"]);
        let git = async |cwd: &str, args: &[&str]| {
            let person = ["-c", "user.name=a", "-c", "user.email=a@example.invalid"];
            let args = [&person[..], args].concat();
            assert!(run(&base.join(cwd), None, &args, None, 0).await.unwrap().ok);
        };
        let (apart, history) = (folder("group/apart"), folder("history"));
        git(".", &["init", "-q", "--separate-git-dir", &history, &apart]).await;
        assert_eq!(who("group/apart").await, ["in the group"]);
        git("extra", &["commit", "-q", "--allow-empty", "-m", "a"]).await;
        git("extra", &["worktree", "add", "-q", &folder("group/tree")]).await;
        assert!(who("group/tree").await.is_empty());
        drop(db);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn says_who_is_busy() {
        let names = |count: usize| {
            ["a", "b", "c", "d"][..count]
                .iter()
                .map(|&name| name.into())
                .collect::<Vec<_>>()
        };
        assert!(
            say_busy(&names(1)).starts_with("'a' is still working in this checkout. Wait for it")
        );
        assert!(say_busy(&names(4)).starts_with("'a', 'b' and 2 more are still"));
        let remotes = ["up", "up/stream"];
        assert_eq!(
            split_remote("up/stream/x/y", &remotes).unwrap(),
            ("up/stream".into(), "x/y")
        );
        assert!(split_remote("other/x", &remotes).is_none());
    }
}
