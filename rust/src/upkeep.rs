//! What the server looks after by itself, when the person wants it: the computer stays awake while an agent works,
//! projects hear what is new on their remote, and the worktrees of deleted chats go away.

use crate::App;
use crate::branches::Changed;
use crate::core::is_working;
use crate::db::Failure;
use crate::extra::process::{self, Limits};
use crate::{git_actions, paths, reservations, workspaces};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOOK: Duration = Duration::from_secs(20);
const ROUND: Duration = Duration::from_secs(10 * 60);
const FIRST: Duration = Duration::from_secs(45);

pub async fn follow(app: App) {
    tokio::join!(stay_awake(&app), look_after(&app));
}

async fn stay_awake(app: &App) {
    let mut awake = None;
    loop {
        let wanted = app.settings.get()["keepAwakeWhileAgentsWork"] != false;
        if wanted && is_working(app).await == Some(true) {
            if awake.is_none() {
                awake = hold_awake();
            }
        } else {
            awake = None;
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// A program of the system that keeps it awake. It ends with this one, however that ends.
#[cfg(unix)]
struct Awake(std::process::Child);

#[cfg(unix)]
impl Drop for Awake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "macos")]
fn hold_awake() -> Option<Awake> {
    let own = std::process::id().to_string();
    let mut command = std::process::Command::new("/usr/bin/caffeinate");
    command.args(["-i", "-w", &own]);
    command.spawn().ok().map(Awake)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn hold_awake() -> Option<Awake> {
    let own = format!("--pid={}", std::process::id());
    let mut command = std::process::Command::new("systemd-inhibit");
    command.args(["--what=idle:sleep", "--who=Slop Factory"]);
    command.args(["--why=An agent is working", "tail", &own, "-f", "/dev/null"]);
    let quiet = std::process::Stdio::null;
    command.stdin(quiet()).stdout(quiet()).stderr(quiet());
    command.spawn().ok().map(Awake)
}

#[cfg(windows)]
fn hold_awake() -> Option<slop_factory_counters::Awake> {
    Some(slop_factory_counters::Awake::new())
}

async fn look_after(app: &App) {
    tokio::time::sleep(FIRST).await;
    loop {
        let settings = app.settings.get();
        if settings["storageCleanup"]["worktreeOnDelete"] == true
            && let Err(error) = remove_worktrees(app).await
        {
            eprintln!("Old worktrees could not be looked at: {error}");
        }
        let pulls = match settings["keepProjectsFresh"].as_str() {
            Some("fetch") => Some(false),
            Some("pull") => Some(true),
            _ => None,
        };
        if let Some(pulls) = pulls
            && let Err(error) = refresh_projects(app, pulls).await
        {
            eprintln!("The projects could not be kept up to date: {error}");
        }
        tokio::time::sleep(ROUND).await;
    }
}

/// The folders of worktrees that only deleted chats had.
fn forsaken(tx: &Connection) -> Result<Vec<PathBuf>, Failure> {
    let mut statement = tx.prepare(
        "SELECT json_extract(payload_json, '$.worktreePath') AS folder
         FROM orchestration_v2_projection_threads WHERE folder IS NOT NULL AND folder <> ''
         GROUP BY folder HAVING count(*) = count(deleted_at)",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let folders = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(folders.iter().map(|it| paths::from_client(it)).collect())
}

/// One with changes that were not committed stays, and so does every branch: only the folder goes.
async fn remove_worktrees(app: &App) -> Result<(), Failure> {
    let managed: Vec<_> = workspaces::managed(app)
        .iter()
        .filter_map(|folder| paths::real(folder))
        .collect();
    for folder in app.db.read(forsaken).await? {
        let Some(folder) = paths::real(&folder) else {
            continue;
        };
        let ours = managed
            .iter()
            .any(|own| folder.starts_with(own) && *own != folder);
        // Without a branch nothing would name its commits any more.
        if !ours
            || git(&folder, &["symbolic-ref", "-q", "HEAD"])
                .await
                .is_none()
        {
            continue;
        }
        let name = folder.to_string_lossy();
        if git_actions::remove_folder(app, &name, &name, false)
            .await
            .is_ok()
        {
            app.shared::<Changed>().tell();
        }
    }
    Ok(())
}

struct Project {
    root: PathBuf,
    /// An agent works in it or in one of its worktrees.
    busy: bool,
}

fn projects(tx: &Connection) -> Result<Vec<Project>, Failure> {
    let mut statement = tx.prepare(
        "SELECT p.workspace_root, EXISTS (SELECT 1 FROM orchestration_v2_projection_threads t
           JOIN orchestration_v2_projection_runs r ON r.thread_id = t.thread_id
           WHERE t.project_id = p.project_id AND r.status IN ('preparing', 'starting', 'running', 'waiting'))
         FROM projection_projects p WHERE p.deleted_at IS NULL",
    )?;
    let rows = statement.query_map([], |row| {
        let root = row.get::<_, String>(0)?;
        Ok(Project {
            root: paths::from_client(&root),
            busy: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

async fn refresh_projects(app: &App, pulls: bool) -> Result<(), Failure> {
    for project in app.db.read(projects).await? {
        if !project.root.is_dir() || paths::is_network(&project.root.to_string_lossy()) {
            continue;
        }
        if refresh(&project.root, pulls && !project.busy).await {
            app.shared::<Changed>().tell();
        }
    }
    Ok(())
}

/// Asks the remote of a branch what is new, and brings it into a folder where nothing else is going on. Gives whether
/// something may have changed.
async fn refresh(root: &Path, pulls: bool) -> bool {
    let upstream = ["rev-parse", "@{upstream}"];
    let Some(before) = git(root, &upstream).await else {
        return false;
    };
    if git(root, &["fetch", "--quiet", "--no-tags"])
        .await
        .is_none()
    {
        return false;
    }
    let after = git(root, &upstream).await;
    let changed = after.as_ref() != Some(&before);
    let clean = ["status", "--porcelain", "--untracked-files=no"];
    if !pulls || git(root, &["rev-parse", "HEAD"]).await == after {
        return changed;
    }
    // An agent that begins now waits for this, and one that has begun goes first.
    let alone = tokio::time::timeout(Duration::from_secs(1), reservations::alone(root));
    let Ok(_alone) = alone.await else {
        return changed;
    };
    if git(root, &clean)
        .await
        .is_some_and(|changes| changes.is_empty())
    {
        let merge = ["merge", "--ff-only", "--quiet", "@{upstream}"];
        return git(root, &merge).await.is_some() || changed;
    }
    changed
}

/// Git that never asks for a password or a key: nobody waits for this work.
async fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let mut command = process::command("git", cwd);
    crate::files::own_repository(&mut command);
    command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GCM_INTERACTIVE", "never");
    if args[0] == "fetch" && std::env::var_os("GIT_SSH_COMMAND").is_none() {
        let own = Box::pin(git(cwd, &["config", "core.sshCommand"])).await;
        let ssh = own.unwrap_or_else(|| "ssh".into());
        command.env("GIT_SSH_COMMAND", format!("{ssh} -o BatchMode=yes"));
    }
    let limits = Limits {
        time: Duration::from_secs(60),
        bytes: 1024 * 1024,
    };
    let ended = process::run(command, None, limits).await.ok()??;
    (ended.code == Some(0)).then(|| ended.text().trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn sh(cwd: &Path, args: &[&str]) -> String {
        let named = [
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b.c",
            "-c",
            "commit.gpgsign=false",
        ];
        let args: Vec<_> = named.iter().chain(args).copied().collect();
        git(cwd, &args)
            .await
            .unwrap_or_else(|| panic!("git {args:?}"))
    }

    #[tokio::test]
    async fn a_project_hears_what_is_new_and_takes_it_only_when_it_is_clean() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        let (remote, own, other) = (base.join("remote"), base.join("own"), base.join("other"));
        std::fs::create_dir_all(&base).unwrap();
        sh(&base, &["init", "-q", "--bare", "-b", "main", "remote"]).await;
        let from = remote.to_string_lossy().into_owned();
        sh(&base, &["clone", "-q", &from, "other"]).await;
        let add = async |name: &str| {
            std::fs::write(other.join(name), name).unwrap();
            sh(&other, &["add", "."]).await;
            sh(&other, &["commit", "-q", "-m", name]).await;
            sh(&other, &["push", "-q", "origin", "HEAD:main"]).await;
        };
        sh(&other, &["checkout", "-q", "-B", "main"]).await;
        add("one").await;
        sh(&base, &["clone", "-q", &from, "own"]).await;
        assert!(!refresh(&own, true).await, "nothing is new");

        add("two").await;
        assert!(refresh(&own, false).await);
        assert!(!own.join("two").exists(), "it only looked");
        std::fs::write(own.join("one"), "mine").unwrap();
        refresh(&own, true).await;
        assert!(
            !own.join("two").exists(),
            "work that is not committed stays alone"
        );
        std::fs::write(own.join("one"), "one").unwrap();
        assert!(refresh(&own, true).await);
        assert!(own.join("two").exists());
        assert!(!refresh(&base, true).await, "no repository");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_worktree_is_forsaken_when_every_chat_in_it_is_deleted() {
        let tx = Connection::open_in_memory().unwrap();
        tx.execute_batch(
            r#"CREATE TABLE orchestration_v2_projection_threads (payload_json TEXT, deleted_at TEXT);
               INSERT INTO orchestration_v2_projection_threads VALUES
                 ('{"worktreePath":"/w/both"}', 'x'), ('{"worktreePath":"/w/both"}', NULL),
                 ('{"worktreePath":"/w/gone"}', 'x'), ('{"worktreePath":null}', 'x');"#,
        )
        .unwrap();
        assert_eq!(forsaken(&tx).unwrap(), [paths::from_client("/w/gone")]);
    }
}
