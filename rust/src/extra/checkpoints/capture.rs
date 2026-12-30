//! Takes a snapshot of a folder: a commit under a hidden ref, made from a scratch index, so the
//! owner's branch, staged changes and files stay as they are.

use super::git::{DURABLE, Git, LONG_PATHS, commit_of, delete_refs, excluded, is_set, submodules};
use crate::db::Failure;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HEAD_MOVES: usize = 512;
const MARK: &str = "T3-Head-Moved-At: ";
const MAX_EMBEDDED: usize = 64;
/// Settings of commands on the scratch index, so that the shared parts of the real one stay.
const SCRATCH: [&str; 8] = [
    "-c",
    "sparse.expectFilesOutsideOfPatterns=false",
    "-c",
    "core.splitIndex=false",
    "-c",
    "splitIndex.sharedIndexExpire=never",
    "-c",
    "core.ignorestat=false",
];

/// What lies between a snapshot and the one before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub from: String,
    pub to: String,
    /// When the earlier one was taken, in seconds since 1970.
    pub from_captured_at: String,
    pub start_head: String,
    pub end_head: String,
    pub unchanged: bool,
}

pub enum Captured {
    /// With the range from the previous snapshot, when there is one.
    Ready(Option<Range>),
    /// The repository ignores this folder, so there is nothing to take a snapshot of.
    Unsupported,
}

struct Repository {
    common_dir: PathBuf,
    index: PathBuf,
    top_level: PathBuf,
    prefix: String,
    head: Option<String>,
}

async fn repository(cwd: &Path) -> Result<Repository, Failure> {
    let found = Git::new(cwd)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .args(["--git-path", "index", "--show-toplevel", "--show-prefix"])
        .args(["--verify", "--quiet", "HEAD"])
        .any()
        .await?;
    let text = found.text();
    let lines: Vec<&str> = text.lines().collect();
    let head = (found.code == Some(0)).then(|| lines.last().copied().unwrap_or_default());
    let expected = if head.is_some() { 5 } else { 4 };
    if !matches!(found.code, Some(0 | 1)) || lines.len() != expected {
        return Err("The repository could not be read, or its Git is older than 2.31".into());
    }
    Ok(Repository {
        common_dir: lines[0].into(),
        index: lines[1].into(),
        top_level: lines[2].into(),
        prefix: lines[3].to_owned(),
        head: head.map(str::to_owned),
    })
}

/// The scratch index, removed with whatever Git left beside it.
struct Scratch(PathBuf);

impl Scratch {
    fn clear(&self) {
        let _ = std::fs::remove_file(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }

    /// Git compares file times with the index's own time, so an older one makes it look again.
    fn set_time(&self, seconds: u64) -> std::io::Result<()> {
        let file = std::fs::File::options().write(true).open(&self.0)?;
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
    }

    fn time(&self) -> Option<u64> {
        seconds(std::fs::metadata(&self.0).ok()?.modified().ok()?, 0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.clear();
    }
}

fn seconds(time: SystemTime, less_ms: u128) -> Option<u64> {
    let ms = time.duration_since(UNIX_EPOCH).ok()?.as_millis();
    let seconds = ms.checked_sub(less_ms)? / 1000;
    u64::try_from(seconds).ok().filter(|seconds| *seconds > 0)
}

#[derive(Clone)]
struct Move {
    to: String,
    at: String,
    reason: String,
}

/// Newest first: the commit each move of HEAD landed on, when, and Git's reason for it.
async fn head_moves(cwd: &Path) -> Vec<Move> {
    let log = Git::new(cwd)
        .args(["-c", "log.showSignature=false", "log", "--walk-reflogs"])
        .args(["-n", &HEAD_MOVES.to_string(), "--date=unix"])
        .args(["--format=%H %gd %gs", "HEAD", "--"])
        .run()
        .await;
    let text = log.map(|log| log.text()).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (to, rest) = line.split_once(" HEAD@{")?;
            let (at, reason) = rest.split_once("} ")?;
            Some(Move {
                to: to.to_owned(),
                at: at.to_owned(),
                reason: reason.to_owned(),
            })
        })
        .collect()
}

/// Whether the ignore rules cover each path. `./` keeps a leading colon from meaning something.
pub async fn ignored(cwd: &Path, paths: &[String]) -> Result<HashSet<String>, Failure> {
    let input: String = paths.iter().map(|path| format!("./{path}\0")).collect();
    let found = Git::new(cwd)
        .args(["check-ignore", "--no-index", "-z", "--stdin"])
        .input(input)
        .any()
        .await?;
    // 1 means that none is.
    if !matches!(found.code, Some(0 | 1)) {
        return Err("The ignored files could not be listed".into());
    }
    Ok(found
        .text()
        .split('\0')
        .filter_map(|path| path.strip_prefix("./"))
        .map(str::to_owned)
        .collect())
}

/// Fills the scratch index with HEAD, reusing what the owner's index knows about unchanged files.
async fn prepare(cwd: &Path, index: &Path, scratch: &Scratch) -> Result<(), Failure> {
    let reused = async {
        let modified = std::fs::metadata(index)?.modified()?;
        // Below the real time even if it was rounded up, so Git's own check stays right.
        let time = seconds(modified, 1).ok_or("no time")?;
        std::fs::copy(index, &scratch.0)?;
        Git::new(cwd)
            .args(SCRATCH)
            .args(["read-tree", "--reset", "HEAD"])
            .index(Some(&scratch.0))
            .run()
            .await?;
        scratch.set_time(time)?;
        // Entries marked "assume unchanged" or "skip" hide edits, so such an index is not reused.
        let tags = Git::new(cwd)
            .args(["ls-files", "-v", "-z"])
            .index(Some(&scratch.0))
            .whole()
            .await?;
        let hides = tags
            .split(|byte| *byte == 0)
            .filter_map(|entry| entry.first())
            .any(|tag| tag.is_ascii_lowercase() || *tag == b'S');
        if hides {
            return Err("entries hide edits".into());
        }
        Ok::<(), Failure>(())
    };
    if reused.await.is_ok() {
        return Ok(());
    }
    scratch.clear();
    Git::new(cwd)
        .args(SCRATCH)
        .args(["read-tree", "HEAD"])
        .index(Some(&scratch.0))
        .run()
        .await?;
    Ok(())
}

fn records(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
}

/// Reads staged additions/deletions from the real index so they can be checked in parallel with
/// other read-only git queries before touching the scratch index.
async fn staged_forced(cwd: &Path, exclude: &[String]) -> Result<Vec<u8>, Failure> {
    Git::new(cwd)
        .args(["-c", "diff.relative=false", "diff", "--cached", "--raw"])
        .args(["--no-abbrev", "--no-renames", "--ignore-submodules=none"])
        .args(["--no-color", "--no-ext-diff", "--no-textconv", "-z"])
        .args(["--ita-visible-in-index", "--diff-filter=AD", "--", "."])
        .args(excluded(exclude))
        .whole()
        .await
}

/// Files that are staged although the repository ignores them. `git add -A` would skip these, and
/// going back to the snapshot would then delete them.
async fn apply_forced(
    cwd: &Path,
    scratch: &Scratch,
    exclude: &[String],
    staged: &[u8],
    all: bool,
    ignore_case: bool,
) -> Result<(), Failure> {
    let (mut added, mut deleted) = (Vec::new(), Vec::new());
    let mut fields = records(staged);
    while let (Some(about), Some(path)) = (fields.next(), fields.next()) {
        let about = String::from_utf8_lossy(about).into_owned();
        let parts: Vec<&str> = about.trim_start_matches(':').split(' ').collect();
        match parts[..] {
            [_, mode, _, id, "A"] => added.push((format!("{mode} {id}\t"), path)),
            [_, _, id, _, "D"] => deleted.push((format!("0 {id}\t"), path)),
            _ => {}
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    let ignored = Git::new(cwd)
        .args(["ls-files", "--cached", "--ignored", "--exclude-standard"])
        .args(["--full-name", "-z", "--", "."])
        .args(excluded(exclude))
        .whole()
        .await?;
    let ignored: HashSet<&[u8]> = records(&ignored).collect();
    added.retain(|(_, path)| all || ignored.contains(path));
    if added.is_empty() {
        return Ok(());
    }
    let names: HashSet<Vec<u8>> = added
        .iter()
        .map(|(_, path)| path.to_ascii_lowercase())
        .collect();
    // A rename that only changes the case would otherwise leave both names in the index.
    deleted.retain(|(_, path)| ignore_case && names.contains(&path.to_ascii_lowercase()));
    let mut input = Vec::new();
    for (about, path) in deleted.iter().chain(&added) {
        input.extend_from_slice(about.as_bytes());
        input.extend_from_slice(path);
        input.push(0);
    }
    let time = scratch.time();
    Git::new(cwd)
        .args(SCRATCH)
        .args(["update-index", "-z", "--index-info"])
        .index(Some(&scratch.0))
        .input(input)
        .run()
        .await?;
    if let Some(time) = time {
        let _ = scratch.set_time(time);
    }
    Ok(())
}

/// Repositories inside the folder that have no commit yet. Git cannot add those.
async fn unborn(cwd: &Path, scratch: &Scratch) -> Result<Vec<String>, Failure> {
    let listed = Git::new(cwd)
        .args(LONG_PATHS)
        .args(["ls-files", "--others", "--exclude-standard", "-z"])
        .args(["--", "."])
        .index(Some(&scratch.0))
        .whole()
        .await?;
    let listed = String::from_utf8_lossy(&listed).into_owned();
    let folders: Vec<&str> = listed
        .split('\0')
        .filter(|path| path.ends_with('/'))
        .collect();
    if folders.len() > MAX_EMBEDDED {
        return Err("Too many folders to look for repositories in".into());
    }
    let mut found = Vec::new();
    for folder in folders {
        let nested = cwd.join(folder);
        if nested.join(".git").exists() && commit_of(&nested, "HEAD").await?.is_none() {
            found.push(folder.to_owned());
        }
    }
    Ok(found)
}

async fn stage(
    cwd: &Path,
    scratch: &Scratch,
    exclude: &[String],
    only_tracked: bool,
) -> Result<(), Failure> {
    let add = |more: Vec<String>, skip_errors: bool| {
        Git::new(cwd)
            .args(SCRATCH)
            .args(DURABLE)
            .args(LONG_PATHS)
            .args(["-c", "core.safecrlf=false", "add"])
            .args(skip_errors.then_some("--ignore-errors"))
            .args([if only_tracked { "-u" } else { "-A" }, "--", "."])
            .args(excluded(exclude))
            .args(excluded(&more).collect::<Vec<_>>())
            .index(Some(&scratch.0))
    };
    let Err(first) = add(Vec::new(), false).run().await else {
        return Ok(());
    };
    // Unreadable files keep their old version, and repositories without a commit are left out.
    let more = unborn(cwd, scratch).await.map_err(|_| first)?;
    let again = add(more, true).any().await?;
    match again.code {
        Some(0 | 1) => Ok(()),
        _ => Err("The files could not be staged for a snapshot".into()),
    }
}

struct Previous {
    commit: String,
    tree: String,
    captured_at: String,
    head: String,
    /// Where HEAD's log stood: a second, and how many moves of that second had been seen.
    mark: Option<(String, usize)>,
}

async fn previous(cwd: &Path, reference: &str) -> Option<Previous> {
    let commit = format!("{reference}^{{commit}}");
    let log = Git::new(cwd)
        .args(["-c", "log.showSignature=false", "log", "--no-walk"])
        .args(["--format=%H %T %ct %P%n%B", &commit])
        .run()
        .await
        .ok()?
        .text();
    let (first, message) = log.split_once('\n')?;
    let mut parts = first.split(' ').map(str::to_owned);
    let (commit, tree) = (parts.next()?, parts.next()?);
    let mark = message.lines().find_map(|line| {
        let (at, count) = line.strip_prefix(MARK)?.split_once(' ')?;
        Some((at.to_owned(), count.parse().ok()?))
    });
    Some(Previous {
        commit,
        tree,
        captured_at: parts.next().unwrap_or_default(),
        head: parts.next().unwrap_or_default(),
        mark,
    })
}

struct TurnStart {
    commit: String,
    tree: String,
    landed_on: String,
}

/// Switching branches changes files that the turn never wrote. The previous snapshot with the
/// switches applied to it is where such a turn really started.
async fn turn_start(
    cwd: &Path,
    scratch: &Scratch,
    previous: &Previous,
    moves: &[Move],
    reference: &str,
) -> Result<Option<TurnStart>, Failure> {
    let Some((marked_at, count)) = &previous.mark else {
        return Ok(None);
    };
    let Some(oldest) = moves.iter().rposition(|entry| entry.at == *marked_at) else {
        return Ok(None);
    };
    // The log was cut off inside that second, so the count cannot be placed.
    let Some(since) = (oldest + 1).checked_sub(*count) else {
        return Ok(None);
    };
    if oldest + 1 == HEAD_MOVES
        || moves
            .get(since)
            .is_none_or(|entry| entry.to != previous.head)
    {
        return Ok(None);
    }
    let switches: Vec<(&str, &str)> = (0..since)
        .rev()
        .map(|at| (moves[at + 1].to.as_str(), &moves[at]))
        .filter(|(from, entry)| {
            entry.reason.starts_with("checkout: moving from ") && *from != entry.to
        })
        .map(|(from, entry)| (from, entry.to.as_str()))
        .collect();
    let Some((_, landed_on)) = switches.last() else {
        return Ok(None);
    };
    let on_scratch = || {
        Git::new(cwd)
            .args(SCRATCH)
            .args(["-c", "index.sparse=false"])
            .index(Some(&scratch.0))
    };
    on_scratch()
        .args(["read-tree", &previous.tree])
        .run()
        .await?;
    for (from, to) in &switches {
        let changes = Git::new(cwd)
            .args(["diff-tree", "-r", "-z", "--no-renames", from, to])
            .whole()
            .await?;
        // A switch succeeds only where the files were unchanged, so each takes the new version.
        let mut input = Vec::new();
        let mut fields = records(&changes);
        while let (Some(about), Some(path)) = (fields.next(), fields.next()) {
            let about = String::from_utf8_lossy(about).into_owned();
            let parts: Vec<&str> = about.trim_start_matches(':').split(' ').collect();
            // A switch leaves a submodule's own files where they were.
            if let [old, new, _, id, _] = parts[..]
                && old != "160000"
                && new != "160000"
            {
                input.extend_from_slice(format!("{new} {id}\t").as_bytes());
                input.extend_from_slice(path);
                input.push(0);
            }
        }
        if !input.is_empty() {
            on_scratch()
                .args(["update-index", "-z", "--index-info"])
                .input(input)
                .run()
                .await?;
        }
    }
    let tree = on_scratch()
        .args(DURABLE)
        .args(["write-tree"])
        .line()
        .await?;
    if tree == previous.tree {
        return Ok(None);
    }
    let commit = Git::new(cwd)
        .args(DURABLE)
        .args([
            "commit-tree",
            &tree,
            "-p",
            landed_on,
            "-p",
            &previous.commit,
        ])
        .args(["-m", &format!("slop checkpoint turn start ref={reference}")])
        .identity()
        // Commits newer than this count as the turn's own.
        .env(
            "GIT_COMMITTER_DATE",
            format!("{} +0000", previous.captured_at),
        )
        .line()
        .await?;
    Ok(Some(TurnStart {
        commit,
        tree,
        landed_on: (*landed_on).to_owned(),
    }))
}

async fn take(
    cwd: &Path,
    reference: &str,
    before: Option<&str>,
    exclude: &[String],
) -> Result<(Captured, PathBuf), Failure> {
    // git add refuses the name of an ignored folder, and skips that folder anyway.
    let skipped = if exclude.is_empty() {
        HashSet::new()
    } else {
        ignored(cwd, exclude).await?
    };
    let exclude: Vec<String> = exclude
        .iter()
        .filter(|path| !skipped.contains(*path))
        .cloned()
        .collect();
    let config_fut = Git::new(cwd)
        .args(["config", "--null", "--get-regexp"])
        .args(["^core\\.(sparsecheckout|ignorecase)$"])
        .any();
    let prev_fut = async {
        match before {
            Some(before) => previous(cwd, before).await,
            None => None,
        }
    };
    // Read-only git queries share no state and run before anything is staged, so run them together.
    let (repository, moves, config, staged, previous) = tokio::join!(
        repository(cwd),
        head_moves(cwd),
        config_fut,
        staged_forced(cwd, &exclude),
        prev_fut,
    );
    let repository = repository?;
    let moves = if repository.head.is_some() {
        moves
    } else {
        Vec::new()
    };
    let config = config?.text();
    if is_set(&config, "core.sparsecheckout") {
        return Err("The Rust server takes no snapshots of a sparse checkout yet".into());
    }
    let folder = repository.prefix.trim_end_matches('/').rsplit('/').next();
    let folder_ignored = match folder {
        Some(name) if !name.is_empty() => !ignored(cwd, &[format!("../{name}")]).await?.is_empty(),
        _ => false,
    };

    let name = format!("t3-checkpoint-index-{}", crate::time::uuid());
    let scratch = Scratch(repository.common_dir.join(name));
    if repository.head.is_some() {
        prepare(cwd, &repository.index, &scratch).await?;
    }
    let ignore_case = is_set(&config, "core.ignorecase");
    let staged = staged?;
    apply_forced(
        cwd,
        &scratch,
        &exclude,
        &staged,
        folder_ignored,
        ignore_case,
    )
    .await?;
    if folder_ignored {
        let tracked = Git::new(cwd)
            .args(["ls-files", "--cached", "-z", "--", "."])
            .index(Some(&scratch.0))
            .run()
            .await?;
        if tracked.stdout.is_empty() {
            return Ok((Captured::Unsupported, repository.top_level));
        }
    }
    stage(cwd, &scratch, &exclude, folder_ignored).await?;
    let tree = Git::new(cwd)
        .args(SCRATCH)
        .args(DURABLE)
        .args(["write-tree"])
        .index(Some(&scratch.0))
        .line()
        .await?;

    let mark = moves
        .first()
        .filter(|last| Some(&last.to) == repository.head.as_ref())
        .map(|last| {
            let count = moves.iter().filter(|entry| entry.at == last.at).count();
            format!("{} {count}", last.at)
        });
    let start = match (&previous, &mark) {
        (Some(previous), Some(_)) => {
            let start = turn_start(cwd, &scratch, previous, &moves, reference).await;
            start.unwrap_or_else(|error| {
                eprintln!("A branch switch could not be told from the turn: {error}");
                None
            })
        }
        _ => None,
    };

    let mut message = format!("slop checkpoint ref={reference}");
    if let Some(mark) = &mark {
        message += &format!("\n\n{MARK}{mark}");
    }
    let head = repository.head.unwrap_or_default();
    let mut parents = Vec::new();
    if !head.is_empty() {
        parents.extend(["-p", head.as_str()]);
    }
    if let Some(start) = &start {
        parents.extend(["-p", start.commit.as_str()]);
    }
    let commit = Git::new(cwd)
        .args(DURABLE)
        .args(["commit-tree", tree.as_str()])
        .args(parents)
        .args(["-m", message.as_str()])
        .identity()
        .line()
        .await?;
    if commit.is_empty() {
        return Err("Git made no commit for a snapshot".into());
    }
    Git::new(cwd)
        .args(DURABLE)
        .args(["update-ref", reference, &commit])
        .run()
        .await?;
    let range = previous.map(|previous| {
        let (from, from_tree, start_head) = match start {
            Some(start) => (start.commit, start.tree, start.landed_on),
            None => (previous.commit, previous.tree, previous.head),
        };
        Range {
            from,
            to: commit,
            from_captured_at: previous.captured_at,
            start_head,
            end_head: head,
            unchanged: tree == from_tree,
        }
    });
    Ok((Captured::Ready(range), repository.top_level))
}

/// Takes the snapshot and points `reference` at it. `before` is the ref of the snapshot to compare
/// with. Folders in `exclude` are left out, because they have snapshots of their own.
pub async fn capture(
    cwd: &Path,
    reference: &str,
    before: Option<&str>,
    exclude: &[String],
) -> Result<Captured, Failure> {
    let (captured, top_level) = take(cwd, reference, before, exclude).await?;
    if matches!(captured, Captured::Ready(_)) && top_level.join(".gitmodules").exists() {
        // The snapshot holds only the commit of each submodule, so those get their own ref.
        for submodule in submodules(cwd).await.unwrap_or_default() {
            let taken = Box::pin(capture(&submodule, reference, None, &[])).await;
            // Without a ref, going back leaves a submodule alone.
            if !matches!(taken, Ok(Captured::Ready(_))) {
                eprintln!("A submodule has no snapshot");
                let _ = delete_refs(&submodule, &[reference.to_owned()]).await;
            }
        }
    }
    Ok(captured)
}
