//! What changed between two snapshots, without what only a pull or a rebase brought in.

use super::capture::Range;
use super::git::{Git, MAX_OUTPUT, excluded};
use super::order;
use crate::db::Failure;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

pub const MAX_BYTES: usize = 10_000_000;
pub const TRUNCATED: &str = "\n\n[truncated]";
/// Windows limits a command line, so many paths go in several commands.
const MAX_PATH_CHARS: usize = 24_000;
const HEAD_MOVES: usize = 512;
/// What `isBinaryFormat` calls binary, whatever the first bytes of the file look like.
const BINARY: &[&str] = &[
    "aac", "aiff", "apng", "avi", "avif", "bmp", "dmg", "docx", "epub", "flac", "gif", "gz",
    "heic", "heif", "ico", "jar", "jfif", "jpeg", "jpg", "m2t", "m2ts", "m4a", "m4v", "mkv", "mov",
    "mp3", "mp4", "odp", "ods", "odt", "oga", "ogg", "ogv", "opus", "otf", "pdf", "png", "pptx",
    "sqlite", "sqlite3", "tar", "tgz", "tif", "tiff", "ttf", "wav", "weba", "webm", "webp", "woff",
    "woff2", "xlsx", "zip",
];

pub struct Comparison<'a> {
    cwd: &'a Path,
    /// Where the later snapshot's turn started, which is not `from` after a branch switch.
    start: String,
    to: String,
    /// The same as its capture returned it, so the refs need no second look.
    range: Option<Range>,
    ignore_whitespace: bool,
    exclude: &'a [String],
}

impl<'a> Comparison<'a> {
    /// Between two refs. A second parent of `to` marks a branch switch during its turn.
    pub async fn between(
        cwd: &'a Path,
        from: &str,
        to: &str,
        ignore_whitespace: bool,
        exclude: &'a [String],
    ) -> Result<Self, Failure> {
        let log = Git::new(cwd)
            .args(["-c", "log.showSignature=false", "log"])
            .args(["--no-walk=unsorted", "--format=%H %P"])
            .args([format!("{from}^{{commit}}"), format!("{to}^2")])
            .any()
            .await?;
        let text = log.text();
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default().split(' ').next();
        let start: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
        let switched = log.code == Some(0) && start.len() > 2 && start.get(2).copied() == first;
        Ok(Comparison {
            cwd,
            start: if switched { start[0] } else { from }.to_owned(),
            to: to.to_owned(),
            range: None,
            ignore_whitespace,
            exclude,
        })
    }

    /// What a capture just returned.
    pub fn captured(cwd: &'a Path, range: Range, exclude: &'a [String]) -> Self {
        Comparison {
            cwd,
            start: range.from.clone(),
            to: range.to.clone(),
            range: Some(range),
            ignore_whitespace: false,
            exclude,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFile {
    path: String,
    previous: Option<String>,
    additions: u64,
    deletions: u64,
}

impl ChangedFile {
    pub fn summary(&self) -> Value {
        json!({
            "path": self.path,
            "kind": "modified",
            "additions": self.additions,
            "deletions": self.deletions,
        })
    }

    /// Whether the turn did not write this file, given the paths it did write.
    fn imported(&self, authored: &HashSet<String>) -> bool {
        !authored.contains(&self.path)
            && self
                .previous
                .as_ref()
                .is_none_or(|previous| !authored.contains(previous))
    }
}

fn is_binary(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| BINARY.contains(&extension.to_lowercase().as_str()))
}

/// Reads `git diff --numstat -z`.
fn parse_numstat(output: &str) -> Vec<ChangedFile> {
    let mut records = output.split('\0');
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        let mut parts = record.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (path, previous) = if path.is_empty() {
            let previous = records.next().map(str::to_owned);
            (records.next().unwrap_or_default(), previous)
        } else {
            (path, None)
        };
        if path.is_empty() {
            continue;
        }
        let binary = added == "-" || is_binary(path);
        let count = |text: &str| if binary { 0 } else { text.parse().unwrap_or(0) };
        files.push(ChangedFile {
            path: path.to_owned(),
            previous,
            additions: count(added),
            deletions: count(deleted),
        });
    }
    files.sort_by_cached_key(|file| order::key(&file.path));
    files
}

async fn compare(
    comparison: &Comparison<'_>,
    numstat: bool,
    files: Option<&[String]>,
    limit: usize,
) -> Result<super::super::process::Finished, Failure> {
    let commits = [&comparison.start, &comparison.to].map(|name| format!("{name}^{{commit}}"));
    let mut paths: Vec<String> = Vec::new();
    match files {
        Some(files) => {
            paths.push("--".into());
            paths.extend(files.iter().map(|file| format!(":(top,literal){file}")));
            paths.extend(excluded(comparison.exclude));
        }
        None if !comparison.exclude.is_empty() => {
            paths.extend(["--".into(), ":(top)".into()]);
            paths.extend(excluded(comparison.exclude));
        }
        None => {}
    }
    Git::new(comparison.cwd)
        .args(["-c", "diff.relative=false"])
        .args(["-c", "diff.suppressBlankEmpty=false", "diff"])
        .args(if numstat {
            &["--numstat", "-z"][..]
        } else {
            &["--patch"]
        })
        .args(["--no-color", "--no-ext-diff", "--no-textconv"])
        .args(["--submodule=short", "--src-prefix=a/", "--dst-prefix=b/"])
        .args(comparison.ignore_whitespace.then_some("--ignore-all-space"))
        .args(commits)
        .args(paths)
        .limit(limit)
        .run()
        .await
}

/// The changed files with their line counts. Imported ones are left out when that can be known.
pub async fn changed_files(comparison: &Comparison<'_>) -> Result<Vec<ChangedFile>, Failure> {
    let (mut files, authored) = both(comparison).await?;
    if let Some(authored) = authored {
        files.retain(|file| !file.imported(&authored));
    }
    Ok(files)
}

async fn both(
    comparison: &Comparison<'_>,
) -> Result<(Vec<ChangedFile>, Option<HashSet<String>>), Failure> {
    let numstat = compare(comparison, true, None, MAX_BYTES);
    let (numstat, authored) = tokio::join!(numstat, authored(comparison));
    let numstat = numstat?;
    if numstat.truncated {
        return Err("The list of changed files is too long".into());
    }
    let authored = authored.unwrap_or_else(|error| {
        eprintln!("The files a turn wrote could not be told from imported ones: {error}");
        None
    });
    Ok((parse_numstat(&numstat.text()), authored))
}

/// Whether anything at all differs.
pub async fn differs(comparison: &Comparison<'_>) -> Result<bool, Failure> {
    let numstat = compare(comparison, true, None, 1).await?;
    Ok(!numstat.stdout.is_empty())
}

fn batches(files: &[ChangedFile]) -> Vec<Vec<String>> {
    let (mut batches, mut batch, mut length) = (Vec::new(), Vec::new(), 0);
    for file in files {
        let paths: Vec<String> = file.previous.iter().chain([&file.path]).cloned().collect();
        let size: usize = paths
            .iter()
            .map(|path| path.encode_utf16().count() + 16)
            .sum();
        if !batch.is_empty() && length + size > MAX_PATH_CHARS {
            batches.push(std::mem::take(&mut batch));
            length = 0;
        }
        batch.extend(paths);
        length += size;
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    batches
}

/// Cuts at a character, not inside one.
fn cut(text: &mut String, mut bytes: usize) {
    while !text.is_char_boundary(bytes) {
        bytes -= 1;
    }
    text.truncate(bytes);
}

/// `None` when nothing was left out, so every changed file counts.
pub async fn retained(comparison: &Comparison<'_>) -> Option<Vec<ChangedFile>> {
    let (all, authored) = both(comparison).await.ok()?;
    let authored = authored?;
    let count = all.len();
    let kept: Vec<_> = all
        .into_iter()
        .filter(|file| !file.imported(&authored))
        .collect();
    (kept.len() != count).then_some(kept)
}

/// The patch, at most `max` bytes with a mark at its end when more was left out.
pub async fn patch(comparison: &Comparison<'_>, max: usize) -> Result<String, Failure> {
    let kept = retained(comparison).await;
    let parts: Vec<Option<Vec<String>>> = match &kept {
        None => vec![None],
        Some(files) => batches(files).into_iter().map(Some).collect(),
    };
    let (mut patch, mut left) = (String::new(), max);
    for files in parts {
        // One byte more tells an exact fit from a patch that was cut.
        let raw = compare(comparison, false, files.as_deref(), left + 1).await?;
        let part = collapse_binary(&raw.text());
        patch += &part;
        if raw.stdout.len() > left {
            let end = patch.len().min(max.saturating_sub(TRUNCATED.len()));
            cut(&mut patch, end);
            patch += TRUNCATED;
            break;
        }
        left = left.saturating_sub(part.len());
    }
    Ok(patch)
}

/// The text of a binary format says nothing, so it becomes the line Git prints for binary files.
fn collapse_binary(patch: &str) -> String {
    let lines: Vec<&str> = patch.split('\n').collect();
    let mut kept = Vec::with_capacity(lines.len());
    let (mut header, mut skipping) = (false, false);
    for (at, line) in lines.iter().enumerate() {
        let mode = || {
            let about = ["index ", "new file mode ", "deleted file mode "];
            about.iter().any(|start| line.starts_with(start))
                && (line.ends_with(" 120000") || line.ends_with(" 160000"))
        };
        if line.starts_with("diff --git ") {
            (header, skipping) = (true, false);
        } else if skipping {
            continue;
        } else if (header && mode()) || line.starts_with("@@") {
            // A link's target is text, whatever its name looks like.
            header = false;
        } else if header
            && let Some(old) = line.strip_prefix("--- ")
            && let Some(new) = lines.get(at + 1).and_then(|next| next.strip_prefix("+++ "))
        {
            let token = |text: &'_ str| text.strip_suffix('\t').unwrap_or(text).to_owned();
            let (old, new) = (token(old), token(new));
            let path = if new == "/dev/null" { &old } else { &new };
            let path = path.strip_prefix('"').unwrap_or(path);
            if is_binary(path.strip_suffix('"').unwrap_or(path)) {
                kept.push(format!("Binary files {old} and {new} differ"));
                skipping = true;
                continue;
            }
        }
        kept.push((*line).to_owned());
    }
    // A skipped last section also skipped the patch's last line end.
    if skipping && patch.ends_with('\n') {
        kept.push(String::new());
    }
    kept.join("\n")
}

struct Reflog {
    commit: String,
    fetched: bool,
    subject: String,
}

fn reflog(line: &str) -> Reflog {
    let mut parts = line.splitn(3, ' ');
    let commit = parts.next().unwrap_or_default().to_owned();
    let fetched = parts
        .next()
        .unwrap_or_default()
        .starts_with("refs/remotes/");
    let subject = parts.next().unwrap_or_default().to_owned();
    Reflog {
        commit,
        fetched,
        subject,
    }
}

/// Whether the entry shows this computer making the commit, not only pointing something at it.
fn created_here(entry: &Reflog) -> bool {
    use regex::Regex;
    use std::sync::LazyLock;
    static MOVED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:$|(?:checkout|reset|branch|clone|fetch)\b",
            r"|[^:]*\((?:start|finish|abort|reset)\): ",
            r"|(?:merge|pull|rebase|cherry-pick)\b[^()]*: fast-forward$)",
        ))
        .expect("a valid pattern")
    });
    !entry.fetched && !MOVED.is_match(&entry.subject)
}

struct History<'a> {
    cwd: &'a Path,
    captured_at: String,
    start_head: String,
    end_head: String,
}

impl History<'_> {
    fn git(&self) -> Git<'_> {
        Git::new(self.cwd)
            .args(["-c", "log.showSignature=false"])
            .args(["-c", "diff.relative=false"])
            .limit(MAX_OUTPUT)
    }

    async fn lines(&self, git: Git<'_>) -> Result<Vec<String>, Failure> {
        let text = git.whole().await?;
        Ok(String::from_utf8_lossy(&text)
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    async fn paths(&self, git: Git<'_>) -> Result<Vec<String>, Failure> {
        let text = git
            .args(["--name-only", "-z", "--no-renames", "--no-ext-diff"])
            .whole()
            .await?;
        Ok(String::from_utf8_lossy(&text)
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The refs that contain any of the commits.
    async fn containing(
        &self,
        commits: &HashSet<String>,
        namespace: &str,
    ) -> Result<Vec<String>, Failure> {
        let input: String = commits.iter().map(|commit| format!("{commit}\n")).collect();
        let listed = self
            .git()
            .args(["rev-list", "--no-walk=unsorted", "--parents", "--stdin"])
            .input(input);
        // A ref that contains a commit also contains its parents, so the oldest are enough.
        let roots: Vec<String> = self
            .lines(listed)
            .await?
            .iter()
            .filter_map(|line| {
                let mut parts = line.split(' ');
                let commit = parts.next()?;
                (!parts.any(|parent| commits.contains(parent))).then(|| commit.to_owned())
            })
            .collect();
        let mut found = Vec::new();
        for some in roots.chunks(256) {
            let contains = some.iter().flat_map(|commit| ["--contains", commit]);
            let refs = self
                .git()
                .args(["for-each-ref", "--format=%(refname)"])
                .args(contains)
                .args([namespace]);
            found.extend(self.lines(refs).await?);
        }
        found.sort();
        found.dedup();
        Ok(found)
    }

    async fn walk(&self, more: &[&str], refs: &[String]) -> Result<Vec<Reflog>, Failure> {
        let log = self
            .git()
            .args(["log", "--walk-reflogs"])
            .args(more)
            .args([format!("--max-age={}", self.captured_at)])
            .args(["--format=%H %gD %gs", "--ignore-missing", "--stdin"])
            .input(refs.join("\n") + "\n");
        let lines = self.lines(log).await?;
        Ok(lines.iter().map(|line| reflog(line)).collect())
    }

    /// Commits that a fetch delivered and that no log shows being made here.
    async fn imported(&self, candidates: &HashSet<String>) -> Result<HashSet<String>, Failure> {
        let remote = self.containing(candidates, "refs/remotes").await?;
        if remote.is_empty() {
            return Ok(HashSet::new());
        }
        let tips: HashSet<String> = self
            .walk(&[], &remote)
            .await?
            .into_iter()
            // A push records commits that this repository already had.
            .filter(|entry| entry.fetched && entry.subject != "update by push")
            .map(|entry| entry.commit)
            .collect();
        if tips.is_empty() {
            return Ok(tips);
        }
        let mut input: String = tips.iter().map(|tip| format!("{tip}\n")).collect();
        input += &format!("^{}\n", self.start_head);
        let recent = self
            .git()
            .args(["rev-list".to_owned()])
            .args([format!("--max-age={}", self.captured_at)])
            .args(["--stdin"])
            .input(input);
        let mut fetched: HashSet<String> = self.lines(recent).await?.into_iter().collect();
        fetched.retain(|commit| candidates.contains(commit));
        if fetched.is_empty() {
            return Ok(fetched);
        }
        // Fetching can also deliver a commit that was made here and pushed. The log of every
        // worktree's HEAD is read, because one may have moved off a commit it made.
        let local = self.containing(&fetched, "refs/heads").await?;
        for entry in self.walk(&["--exclude=refs/*", "--all"], &local).await? {
            if created_here(&entry) {
                fetched.remove(&entry.commit);
            }
        }
        Ok(fetched)
    }

    async fn commit_paths(&self, args: Vec<String>, input: String) -> Result<Vec<String>, Failure> {
        // Shows only what a merge itself decided, such as solved conflicts. Needs Git 2.36.
        let log = self
            .git()
            .args(["log"])
            .args(args)
            .args(["--format=", "--diff-merges=remerge"])
            .input(input);
        self.paths(log).await
    }

    async fn own_commits(&self) -> Result<Vec<String>, Failure> {
        let between = format!("{}..{}", self.start_head, self.end_head);
        let age = format!("--max-age={}", self.captured_at);
        let recent = self
            .lines(self.git().args(["rev-list", &age, &between]))
            .await?;
        let mut unproven: HashSet<String> = recent.iter().cloned().collect();
        if !recent.is_empty() && recent.len() <= HEAD_MOVES {
            // A quick look first: HEAD's own log usually shows all of them being made here.
            let log = self
                .git()
                .args(["log", "--walk-reflogs"])
                .args([format!("--max-count={HEAD_MOVES}"), "HEAD".into()])
                .args([format!("--since=@{}", self.captured_at)])
                .args(["--format=%H %gD %gs"])
                .time(Duration::from_secs(1));
            for line in self.lines(log).await.unwrap_or_default() {
                let entry = reflog(&line);
                if created_here(&entry) {
                    unproven.remove(&entry.commit);
                }
            }
        }
        let imported = if unproven.is_empty() {
            HashSet::new()
        } else {
            // Without readable logs every commit counts as the turn's.
            self.imported(&unproven).await.unwrap_or_default()
        };
        Ok(recent
            .into_iter()
            .filter(|commit| !imported.contains(commit))
            .collect())
    }
}

/// The paths a turn wrote itself. `None` when HEAD did not move, because then it wrote them all.
async fn authored(comparison: &Comparison<'_>) -> Result<Option<HashSet<String>>, Failure> {
    let (cwd, start, to) = (comparison.cwd, &comparison.start, &comparison.to);
    let history = match &comparison.range {
        Some(range) => History {
            cwd,
            captured_at: range.from_captured_at.clone(),
            start_head: range.start_head.clone(),
            end_head: range.end_head.clone(),
        },
        None => {
            let log = Git::new(cwd)
                .args(["-c", "log.showSignature=false", "log"])
                .args(["--no-walk=unsorted", "--format=%ct %P"])
                .args([format!("{start}^{{commit}}"), format!("{to}^{{commit}}")])
                .run()
                .await?
                .text();
            let mut lines = log.lines().map(|line| line.split(' ').map(str::to_owned));
            let mut from = lines.next().ok_or("no commit")?;
            let captured_at = from.next().unwrap_or_default();
            let start_head = from.next().unwrap_or_default();
            // The same commit twice is one line.
            let end_head = lines.next().and_then(|mut line| line.nth(1));
            History {
                cwd,
                captured_at,
                end_head: end_head.unwrap_or_else(|| start_head.clone()),
                start_head,
            }
        }
    };
    let (first, last) = (&history.start_head, &history.end_head);
    if first.is_empty() || last.is_empty() || first == last {
        return Ok(None);
    }
    let before = history.git().args(["diff", first]);
    let before = before.args([format!("{start}^{{commit}}")]);
    let after = history.git().args(["diff", last]);
    let after = after.args([format!("{to}^{{commit}}")]);
    let undone = vec![format!("{last}..{first}")];
    let (before, after, undone, own) = tokio::try_join!(
        history.paths(before),
        history.paths(after),
        history.commit_paths(undone, String::new()),
        history.own_commits(),
    )?;
    let mut paths: HashSet<String> = before.into_iter().chain(after).chain(undone).collect();
    if !own.is_empty() {
        let args = vec!["--no-walk=unsorted".to_owned(), "--stdin".to_owned()];
        paths.extend(history.commit_paths(args, own.join("\n") + "\n").await?);
    }
    Ok(Some(paths))
}
