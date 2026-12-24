//! Git as the checkpoints use it: its own settings, limits on time and output, and an error for
//! every exit code that is not expected.

use super::super::process::{self, Finished, Limits};
use crate::db::Failure;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

pub const MAX_OUTPUT: usize = 16 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// Objects and refs reach the disk before the ref that names them, so a crash leaves no broken one.
pub const DURABLE: &[&str] = &[
    "-c",
    "core.fsync=objects,reference",
    "-c",
    "core.fsyncMethod=fsync",
    #[cfg(any(windows, target_os = "macos"))]
    "-c",
    #[cfg(any(windows, target_os = "macos"))]
    "core.fsyncMethod=batch",
];

/// Paths longer than Windows usually allows exist, whatever the owner's Git settings say.
pub const LONG_PATHS: &[&str] = &[
    #[cfg(windows)]
    "-c",
    #[cfg(windows)]
    "core.longpaths=true",
];

pub const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Slop Factory"),
    ("GIT_AUTHOR_EMAIL", "t3code@users.noreply.github.com"),
    ("GIT_COMMITTER_NAME", "Slop Factory"),
    ("GIT_COMMITTER_EMAIL", "t3code@users.noreply.github.com"),
];

/// Variables that would point Git at another repository, as a hook sets them.
const SELECTORS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

pub struct Git<'a> {
    cwd: &'a Path,
    args: Vec<OsString>,
    envs: Vec<(&'static str, OsString)>,
    input: Option<Vec<u8>>,
    limit: usize,
    time: Duration,
}

impl<'a> Git<'a> {
    pub fn new(cwd: &'a Path) -> Self {
        Git {
            cwd,
            args: Vec::new(),
            envs: Vec::new(),
            input: None,
            limit: MAX_OUTPUT,
            time: TIME_LIMIT,
        }
    }

    pub fn args<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut self, args: I) -> Self {
        self.args
            .extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        self
    }

    pub fn env(mut self, name: &'static str, value: impl AsRef<OsStr>) -> Self {
        self.envs.push((name, value.as_ref().to_owned()));
        self
    }

    /// Works on another index file than the repository's own.
    pub fn index(self, index: Option<&Path>) -> Self {
        match index {
            Some(index) => self.env("GIT_INDEX_FILE", index),
            None => self,
        }
    }

    pub fn identity(mut self) -> Self {
        self.envs
            .extend(IDENTITY.map(|(name, value)| (name, value.into())));
        self
    }

    pub fn input(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.input = Some(input.into());
        self
    }

    /// Keeps this many bytes of the output and drops the rest.
    pub fn limit(mut self, bytes: usize) -> Self {
        self.limit = bytes;
        self
    }

    pub fn time(mut self, time: Duration) -> Self {
        self.time = time;
        self
    }

    fn command(&self) -> Command {
        let mut command = crate::files::git(self.cwd);
        process::own_group(&mut command);
        for name in SELECTORS {
            command.env_remove(name);
        }
        command
            // A folder in a project can pose as a repository whose settings start programs.
            .args(["-c", "safe.bareRepository=explicit"])
            .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
            .env("LC_ALL", "C")
            .envs(self.envs.iter().map(|(name, value)| (name, value)))
            .args(&self.args);
        command
    }

    /// The result, whatever the exit code. An error means Git did not run or took too long.
    pub async fn any(self) -> Result<Finished, Failure> {
        let command = self.command();
        let limits = Limits {
            time: self.time,
            bytes: self.limit,
        };
        let input = self.input.as_deref();
        let finished = process::run(command, input, limits).await?;
        finished.ok_or_else(|| "Git took too long".into())
    }

    /// The result when Git ends well.
    pub async fn run(self) -> Result<Finished, Failure> {
        let name = self
            .args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .find(|arg| !arg.starts_with('-') && !arg.contains('='))
            .unwrap_or_default()
            .into_owned();
        let finished = self.any().await?;
        if finished.code == Some(0) {
            return Ok(finished);
        }
        let error = finished.error_text();
        let locked = error.contains(".lock': File exists");
        Err(if locked {
            LOCKED.into()
        } else {
            let first = error.lines().next().unwrap_or_default();
            format!("git {name} failed: {first}").into()
        })
    }

    /// The first line of what Git prints.
    pub async fn line(self) -> Result<String, Failure> {
        let text = self.run().await?.text();
        Ok(text.lines().next().unwrap_or_default().to_owned())
    }

    /// All of the output. An error when it is longer than the limit, so nothing is missed.
    pub async fn whole(self) -> Result<Vec<u8>, Failure> {
        let finished = self.run().await?;
        if finished.truncated {
            return Err("Git printed more than expected".into());
        }
        Ok(finished.stdout)
    }
}

pub const LOCKED: &str =
    "Git's index is locked. Wait for other Git operations to finish, then try again.";

/// The commit a ref names, or `None` when there is no such ref.
pub async fn commit_of(cwd: &Path, reference: &str) -> Result<Option<String>, Failure> {
    let commit = format!("{reference}^{{commit}}");
    let found = Git::new(cwd)
        .args(["rev-parse", "--verify", "--quiet", &commit])
        .any()
        .await?;
    let error = found.error_text();
    let broken = error
        .lines()
        .any(|line| line.starts_with("error:") || line.starts_with("fatal:"));
    match found.code {
        Some(0) => Ok(Some(found.text().trim().to_owned()).filter(|commit| !commit.is_empty())),
        // An unreadable object also ends with 1, but says so.
        Some(1) if !broken => Ok(None),
        _ => Err(format!("A ref could not be read: {}", error.trim()).into()),
    }
}

/// Whether a folder belongs to a repository. An error is not proof that it does not.
pub async fn is_repository(cwd: &Path) -> Result<bool, Failure> {
    let found = Git::new(cwd)
        .args(["rev-parse", "--is-inside-work-tree"])
        .any()
        .await?;
    if found.code == Some(0) {
        return Ok(found.text().trim() == "true");
    }
    let error = found.error_text();
    if error.contains("not a git repository") {
        return Ok(false);
    }
    Err(format!("The repository could not be read: {}", error.trim()).into())
}

pub async fn delete_refs(cwd: &Path, references: &[String]) -> Result<(), Failure> {
    if references.is_empty() {
        return Ok(());
    }
    let input: String = references
        .iter()
        .map(|reference| format!("delete {reference}\0\0"))
        .collect();
    let deleted = Git::new(cwd)
        .args(["update-ref", "--stdin", "-z"])
        .input(input)
        .any()
        .await?;
    if deleted.code != Some(0) {
        // One locked ref stops the whole batch, so each gets its own try.
        for reference in references {
            Git::new(cwd)
                .args(["update-ref", "-d", reference])
                .any()
                .await?;
        }
    }
    if has_gitlinks(cwd).await {
        for submodule in submodules(cwd).await.unwrap_or_default() {
            Box::pin(delete_refs(&submodule, references)).await?;
        }
    }
    Ok(())
}

/// Whether the index holds submodules, which Git can find even without `.gitmodules`.
pub async fn has_gitlinks(cwd: &Path) -> bool {
    let listed = Git::new(cwd)
        .args(["ls-files", "--format=%(objectmode)", "-z"])
        .run()
        .await;
    listed.map_or(true, |listed| {
        listed.truncated || listed.text().contains("160000\0")
    })
}

/// The checked out submodules in or below a folder.
pub async fn submodules(cwd: &Path) -> Result<Vec<PathBuf>, Failure> {
    let script = r#"printf "%s\0" "$displaypath""#;
    let listed = Git::new(cwd)
        .args(["submodule", "foreach", "--quiet", script])
        .whole()
        .await?;
    Ok(String::from_utf8_lossy(&listed)
        .split('\0')
        .filter(|path| !path.is_empty() && !path.starts_with("../"))
        .map(|path| cwd.join(path))
        .collect())
}

/// Leaves folders with checkpoints of their own out of a command on `.`.
pub fn excluded(paths: &[String]) -> impl Iterator<Item = String> {
    paths.iter().map(|path| format!(":(exclude,literal){path}"))
}

/// The last value of a setting in the output of `git config --null --get-regexp`.
pub fn is_set(config: &str, name: &str) -> bool {
    let value = config.split('\0').rev().find_map(|entry| {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
        key.eq_ignore_ascii_case(name).then_some(value)
    });
    value.is_some_and(|value| {
        let value = value.to_ascii_lowercase();
        matches!(value.as_str(), "true" | "yes" | "on")
            || value.parse::<i64>().is_ok_and(|number| number != 0)
    })
}
