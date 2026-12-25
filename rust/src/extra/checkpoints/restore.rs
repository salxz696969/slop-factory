//! Puts the files of a folder back as a snapshot has them. This throws work away, so everything
//! is checked first, the present state is kept until the end, and a failure puts it back.

use super::capture::{Captured, capture};
use super::git::{
    Git, LONG_PATHS, commit_of, delete_refs, excluded, has_gitlinks, is_set, submodules,
};
use crate::db::Failure;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Without this the folder can be gone after its last tracked file is.
fn recreate(cwd: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(cwd)
        .map_err(|error| format!("The folder could not be made again: {error}").into())
}

async fn reset_index(cwd: &Path, scope: &[String]) -> Result<(), Failure> {
    recreate(cwd)?;
    Git::new(cwd)
        .args(LONG_PATHS)
        .args(["reset", "--quiet", "--"])
        .args(scope)
        .run()
        .await?;
    Ok(())
}

fn removed_something(output: &str) -> bool {
    output.lines().any(|line| line.starts_with("Removing "))
}

/// Removes the files that the snapshot does not have. Ignored files stay.
async fn clean(cwd: &Path, scope: &[String]) -> Result<(), Failure> {
    let clean = |flags: &'static str| {
        Git::new(cwd)
            .args(LONG_PATHS)
            .args(["clean", flags, "--"])
            .args(scope)
    };
    let mut last = clean("-fd").any().await?;
    // Removing a new .gitignore shows the files it hid, so look again until nothing is left.
    for _ in 1..4 {
        if last.code != Some(0) || !removed_something(&last.text()) {
            break;
        }
        recreate(cwd)?;
        last = clean("-fd").any().await?;
    }
    if last.code == Some(0) {
        if removed_something(&last.text()) {
            recreate(cwd)?;
            let left = clean("-dn").run().await?.text();
            if left.lines().any(|line| line.starts_with("Would remove ")) {
                return Err("New files could not all be removed".into());
            }
        }
        return Ok(());
    }
    // Git can remove everything inside and then fail to remove the folder itself.
    let error = last.error_text();
    let emptied = last.code == Some(1)
        && error.trim().starts_with("warning: failed to remove ./: ")
        && error.trim().lines().count() == 1
        && std::fs::read_dir(cwd).is_ok_and(|mut entries| entries.next().is_none());
    if emptied {
        Ok(())
    } else {
        Err("New files could not be removed".into())
    }
}

/// Makes the folder's files those of the snapshot. `false` when there is no such snapshot.
async fn files(cwd: &Path, reference: &str, exclude: &[String]) -> Result<bool, Failure> {
    let Some(commit) = commit_of(cwd, reference).await? else {
        return Ok(false);
    };
    let mut scope = vec![".".to_owned()];
    scope.extend(excluded(exclude));
    let config = Git::new(cwd)
        .args(["config", "--null", "--get-regexp"])
        .args(["^core\\.(sparsecheckout|ignorecase)$"])
        .any()
        .await?
        .text();
    if is_set(&config, "core.sparsecheckout") {
        return Err("The Rust server cannot go back in a sparse checkout yet".into());
    }
    let with_tree = format!("--with-tree={commit}");
    let tracked = Git::new(cwd)
        .args(["ls-files", "--cached", with_tree.as_str(), "-z", "--"])
        .args(&scope)
        .limit(1)
        .run()
        .await?;
    // With nothing in the index or the snapshot, git restore finds nothing to match.
    if !tracked.stdout.is_empty() {
        let restore = || {
            Git::new(cwd)
                .args(LONG_PATHS)
                .args(["restore", "--source", commit.as_str(), "--worktree"])
                .args(["--staged", "--ignore-skip-worktree-bits", "--"])
                .args(&scope)
        };
        restore().run().await?;
        recreate(cwd)?;
        if is_set(&config, "core.ignorecase") {
            // Removing `components/a` also deletes the `Components/a` that was just written, so a
            // second pass writes back what is missing.
            let missing = Git::new(cwd)
                .args(LONG_PATHS)
                .args(["ls-files", "--deleted", "-z", "--"])
                .args(&scope)
                .limit(1)
                .run()
                .await?;
            if !missing.stdout.is_empty() {
                restore().run().await?;
            }
        }
    }
    let cleaned = clean(cwd, &scope).await;
    reset_index(cwd, &scope).await?;
    cleaned?;
    if has_gitlinks(cwd).await {
        // One without this ref was not in the snapshot, and it could hold work, so it stays.
        for submodule in submodules(cwd).await.unwrap_or_default() {
            if Box::pin(files(&submodule, reference, &[])).await.is_err() {
                eprintln!("A submodule could not be put back");
            }
        }
    }
    Ok(true)
}

/// What is staged in a repository and in the submodules inside it.
async fn save_staged(cwd: &Path) -> Vec<Staged> {
    let mut saved = match Staged::save(cwd).await {
        Ok(staged) => vec![staged],
        Err(error) => {
            eprintln!("What is staged could not be kept before going back: {error}");
            Vec::new()
        }
    };
    if has_gitlinks(cwd).await {
        for submodule in submodules(cwd).await.unwrap_or_default() {
            saved.extend(Box::pin(save_staged(&submodule)).await);
        }
    }
    saved
}

/// A copy of what is staged, which a snapshot does not hold: conflicts and marks on entries.
struct Staged {
    index: PathBuf,
    copy: PathBuf,
}

impl Staged {
    async fn save(cwd: &Path) -> Result<Self, Failure> {
        let index = Git::new(cwd)
            .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
            .line()
            .await?;
        let index = PathBuf::from(index);
        let folder = index.parent().ok_or("no index")?;
        let folder = folder.join(format!("t3-index-{}", crate::time::uuid()));
        let copy = folder.join("index");
        let modified = std::fs::metadata(&index)?.modified()?;
        std::fs::create_dir(&folder)?;
        let staged = Staged { index, copy };
        std::fs::copy(&staged.index, &staged.copy)?;
        let time = modified.duration_since(UNIX_EPOCH)?.as_secs();
        std::fs::File::options()
            .write(true)
            .open(&staged.copy)?
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(time))?;
        // The shared half of a split index can disappear while the copy still needs it.
        Git::new(cwd)
            .args(LONG_PATHS)
            .args(["-c", "core.splitIndex=false"])
            .args(["update-index", "--no-split-index"])
            .index(Some(&staged.copy))
            .run()
            .await?;
        Ok(staged)
    }

    /// Holds Git's own lock meanwhile, so a Git command that runs now is not overwritten.
    fn put_back(&self) -> std::io::Result<()> {
        let mut lock = self.index.clone().into_os_string();
        lock.push(".lock");
        std::fs::File::create_new(&lock)?;
        let moved = std::fs::rename(&self.copy, &self.index);
        let _ = std::fs::remove_file(&lock);
        moved
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(folder) = self.copy.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Goes back to `reference`, or changes nothing. `keep` is the ref that holds the present state
/// meanwhile. One that an earlier failure left is still the only copy, so it is never replaced.
/// `later` keeps what a person did since an attempt that was cut short, and stays.
pub async fn restore(
    cwd: &Path,
    reference: &str,
    keep: &str,
    later: Option<&str>,
    exclude: &[String],
) -> Result<(), Failure> {
    if commit_of(cwd, reference).await?.is_none() {
        return Err("Checkpoint ref is unavailable.".into());
    }
    if let Some(later) = later {
        if !matches!(
            capture(cwd, later, None, exclude).await?,
            Captured::Ready(_)
        ) {
            return Err("The present state of the folder could not be kept".into());
        }
        eprintln!("Going back was cut short. The files as they were at this start are in {later}");
    }
    let kept = commit_of(cwd, keep).await?.is_some();
    let staged = if kept {
        Vec::new()
    } else {
        let staged = save_staged(cwd).await;
        if !matches!(capture(cwd, keep, None, exclude).await?, Captured::Ready(_)) {
            return Err("The present state of the folder could not be kept".into());
        }
        staged
    };
    let failure = match files(cwd, reference, exclude).await {
        Ok(true) => None,
        Ok(false) => Some("Checkpoint ref is unavailable.".into()),
        Err(error) => Some(error),
    };
    if let Some(failure) = failure {
        match files(cwd, keep, exclude).await {
            Ok(true) => {
                for staged in &staged {
                    if let Err(error) = staged.put_back() {
                        eprintln!("What was staged could not be put back: {error}");
                    }
                }
            }
            // The ref stays: it is the only copy of how the folder was.
            _ => {
                eprintln!("Going back failed halfway. The state before it is in {keep}");
                return Err(failure);
            }
        }
        let _ = delete_refs(cwd, &[keep.to_owned()]).await;
        return Err(failure);
    }
    if let Err(error) = delete_refs(cwd, &[keep.to_owned()]).await {
        eprintln!("The state from before going back is still kept: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_is_staged_in_a_submodule_comes_back_too() {
        let base = std::env::temp_dir().join(crate::time::uuid());
        let (inner, outer) = (base.join("inner"), base.join("outer"));
        let git = async |cwd: &Path, args: &[&str]| {
            let git = Git::new(cwd).args(["-c", "protocol.file.allow=always"]);
            git.identity().args(args).run().await.unwrap().text()
        };
        for folder in [&inner, &outer] {
            std::fs::create_dir_all(folder).unwrap();
            git(folder, &["init", "-q"]).await;
            std::fs::write(folder.join("a"), "one\n").unwrap();
            git(folder, &["add", "."]).await;
            git(folder, &["commit", "-qm", "first"]).await;
        }
        let from = inner.to_string_lossy();
        git(&outer, &["submodule", "--quiet", "add", &from, "sub"]).await;
        let submodule = outer.join("sub");
        let mut before = Vec::new();
        for folder in [&outer, &submodule] {
            std::fs::write(folder.join("a"), "staged\n").unwrap();
            git(folder, &["add", "a"]).await;
            std::fs::write(folder.join("a"), "not staged\n").unwrap();
            before.push(git(folder, &["diff", "--cached"]).await);
        }
        let saved = save_staged(&outer).await;
        for folder in [&outer, &submodule] {
            git(folder, &["reset", "--quiet"]).await;
        }
        for staged in &saved {
            staged.put_back().unwrap();
        }
        for (folder, before) in [&outer, &submodule].into_iter().zip(before) {
            assert!(before.contains("+staged"));
            assert_eq!(git(folder, &["diff", "--cached"]).await, before);
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
