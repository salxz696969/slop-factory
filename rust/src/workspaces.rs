//! The folders this server knows: projects, their extra folders, and worktrees of threads. A client
//! names a folder in most requests, and writing or running Git happens only in these.

use crate::App;
use crate::db::Failure;
use crate::files::{ask, git};
use crate::paths::{self, real};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

struct Known {
    projects: Vec<(String, PathBuf)>,
    folders: Vec<PathBuf>,
    /// A thread's worktree and its project.
    worktrees: Vec<(PathBuf, String)>,
}

fn read(connection: &Connection) -> Result<Known, Failure> {
    let mut query = connection.prepare_cached(
        "SELECT project_id, workspace_root, tracked_folders_json FROM projection_projects
         WHERE deleted_at IS NULL",
    )?;
    let rows = query.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let (mut projects, mut folders) = (Vec::new(), Vec::new());
    for row in rows {
        let (id, root, tracked) = row?;
        projects.push((id, paths::from_client(&root)));
        let tracked: serde_json::Value = serde_json::from_str(&tracked).unwrap_or_default();
        let paths = tracked.as_array().into_iter().flatten();
        folders.extend(paths.filter_map(|folder| folder["path"].as_str().map(PathBuf::from)));
    }
    let mut query = connection.prepare_cached(
        "SELECT DISTINCT json_extract(payload_json, '$.worktreePath'), project_id
         FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND json_extract(payload_json, '$.worktreePath') IS NOT NULL",
    )?;
    let worktrees = query
        .query_map([], |row| Ok((row.get::<_, String>(0)?.into(), row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(Known {
        projects,
        folders,
        worktrees,
    })
}

/// Where this server keeps worktrees: the folder in the settings now, those from before, and its own.
pub fn managed(app: &App) -> Vec<PathBuf> {
    let data_dir = app.identity.data_dir.as_path();
    let own = data_dir.parent().unwrap_or(data_dir).join("worktrees");
    let settings = app.settings.get();
    let before = settings["previousWorktreesDirectories"].as_array();
    let chosen =
        std::iter::once(&settings["worktreesDirectory"]).chain(before.into_iter().flatten());
    let chosen = chosen
        .filter_map(|path| path.as_str())
        .filter(|path| !path.is_empty())
        .map(|path| paths::tidy(&paths::from_client(path)))
        // A whole drive would make every folder known.
        .filter(|path| path.is_absolute() && path.parent().is_some());
    let earlier = crate::home::earlier_folders(data_dir);
    let earlier = earlier.into_iter().filter(|path| path.parent().is_some());
    std::iter::once(own).chain(chosen).chain(earlier).collect()
}

/// Whether a folder is in one that the server knows, after links are followed.
pub async fn knows(app: &App, folder: &str) -> bool {
    let Some(folder) = real(&paths::tidy(&paths::from_client(folder))) else {
        return false;
    };
    let known = match app.db.read(read).await {
        Ok(known) => known,
        Err(error) => {
            eprintln!("The projects could not be read: {error}");
            return false;
        }
    };
    let within = |root: &Path| {
        let root = real(root).unwrap_or_else(|| paths::tidy(root));
        root.parent().is_some() && folder.starts_with(root)
    };
    let managed = managed(app);
    let projects = known.projects.iter().map(|(_, root)| root);
    if managed
        .iter()
        .chain(projects)
        .chain(&known.folders)
        .any(|root| within(root))
    {
        return true;
    }
    // A thread can say any folder is its worktree, so Git must say the same.
    for (worktree, project) in &known.worktrees {
        if !worktree.is_absolute() || !within(worktree) || real(worktree).is_none() {
            continue;
        }
        let own = paths::tidy(worktree);
        if managed.iter().any(|folder| own.starts_with(folder)) {
            return true;
        }
        let root = known.projects.iter().find(|(id, _)| id == project);
        if let Some((_, root)) = root
            && let Some(worktree) = real(worktree)
            && worktrees(root).await.contains(&worktree)
        {
            return true;
        }
    }
    false
}

/// The worktrees that Git lists for a repository, as real paths.
pub async fn worktrees(root: &Path) -> Vec<PathBuf> {
    let mut command = git(root);
    command.args(["worktree", "list", "--porcelain"]);
    let Ok(output) = ask(command, None).await else {
        return Vec::new();
    };
    let list = output.text();
    let paths = list
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "));
    paths.filter_map(|path| real(Path::new(path))).collect()
}
