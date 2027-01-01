//! What changed in a project, for the review panel. Git does the comparing; nothing is written
//! to the project or its repository.

use crate::db::Failure;
use crate::extra::process::Tree;
use crate::files::git;
use crate::registry::{Outcome, Registry};
use crate::rpc::{Reply, failed};
use crate::{App, files};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;
const MAX_PATCH_BYTES: usize = 120_000;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_UNTRACKED: usize = 5_000;
const MAX_COMMITS: usize = 100;
const TIME: Duration = Duration::from_secs(30);
const STATUS_EVERY: Duration = Duration::from_secs(3);
pub const TRUNCATED: &str = "\n\n[truncated]";
const DIFF: [&str; 8] = [
    "-c",
    "diff.suppressBlankEmpty=false",
    "diff",
    "--find-renames",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
];
const BINARY: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico", "mp4", "webm", "mov", "mp3",
    "wav", "ogg", "flac", "m4a", "woff", "woff2", "ttf", "otf", "zip", "gz", "tar", "7z", "sqlite",
    "sqlite3", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub",
];

pub fn register(registry: &mut Registry) {
    let files_read = "filesystem:read";
    registry.method("review.getBranchCommits", files_read, |call| async move {
        Ok(commits(&call.app, &call.payload).await)
    });
    registry.method(
        "review.getDiffFileContents",
        files_read,
        |call| async move {
            let data_dir = call.app.identity.data_dir.clone();
            Ok(contents(&call.app, &data_dir, &call.payload).await)
        },
    );
    registry.method("review.getDiffPreview", files_read, |call| async move {
        Ok(preview(&call.app, &call.payload, crate::time::now()).await)
    });
    registry.method(
        "subscribeVcsBranch",
        "orchestration:read",
        |call| async move { subscribe_branch(&call.app, &call.text("cwd"), &call.reply).await },
    );
    registry.method(
        "subscribeVcsStatus",
        "orchestration:read",
        |call| async move {
            subscribe_status(&call.app, &call.text("cwd"), &call.payload, &call.reply).await
        },
    );
}

async fn subscribe_branch(app: &App, cwd: &str, reply: &Reply) -> Outcome {
    let mut changed = app.shared::<crate::branches::Changed>().watch();
    let args = ["rev-parse", "--git-path", "HEAD"];
    let head = line(Path::new(cwd), &args).await;
    let head = head.map(|path| Path::new(cwd).join(path));
    let (mut last, mut seen) = (Value::Null, None);
    loop {
        // Git writes this small file when another branch is chosen, so only it is read each time.
        let now = head.as_ref().and_then(|head| std::fs::read(head).ok());
        if last.is_null() || now != seen || head.is_none() {
            seen = now;
            let branch = files::branch(cwd).await;
            if branch != last {
                last = branch;
                if !reply.chunk(&last.to_string()).await {
                    return Ok(Ok("null".into()));
                }
            }
        }
        let _ = tokio::time::timeout(STATUS_EVERY, changed.changed()).await;
    }
}

/// Looks again every few seconds, but only while someone watches this project.
async fn subscribe_status(app: &App, cwd: &str, payload: &Value, reply: &Reply) -> Outcome {
    let mut last = Value::Null;
    let mut tag = "snapshot";
    let mut changed = app.shared::<crate::branches::Changed>().watch();
    loop {
        let start = std::time::Instant::now();
        let mut state = match status(app, cwd).await {
            Ok(status) => status,
            Err(cause) if tag == "snapshot" => return Ok(Err(cause)),
            // Git can fail for a moment while something else changes the repository.
            Err(_) => last.clone(),
        };
        let took = start.elapsed();
        if state != last {
            last = state.clone();
            if payload["omitWorkingTreeFiles"] == true {
                state["workingTree"]["files"] = json!([]);
                state["workingTree"]["filesOmitted"] = true.into();
            }
            let mut event = json!({ "_tag": tag, "local": state });
            if tag == "snapshot" {
                event["remote"] = Value::Null;
            }
            if !reply.chunk(&event.to_string()).await {
                return Ok(Ok("null".into()));
            }
            tag = "localUpdated";
        }
        // A large project takes longer to look at, so it is looked at less often.
        let _ = tokio::time::timeout(STATUS_EVERY.max(took * 20), changed.changed()).await;
    }
}

pub struct Output {
    pub text: String,
    pub ok: bool,
    pub truncated: bool,
}

/// An index of its own for reading untracked files, removed afterwards.
pub struct Index(PathBuf);

/// Copies an index with its time. Git looks at a file again when it changed after that time, so a
/// newer one could hide a change.
pub fn copy_index(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::time::{Duration, UNIX_EPOCH};
    let modified = std::fs::metadata(from)?.modified()?;
    std::fs::copy(from, to)?;
    let seconds = modified
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let copy = std::fs::File::options().write(true).open(to)?;
    copy.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
}

impl Index {
    /// A copy of the project's index, so that Git knows which files are unchanged.
    pub async fn copy_of(root: &Path) -> Result<Self, Failure> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("slop-review-{}-{number}", std::process::id());
        let index = Index(std::env::temp_dir().join(name));
        #[cfg_attr(windows, allow(unused_mut))]
        let mut folder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(&index.0)?;
        let real = line(root, &["rev-parse", "--git-path", "index"])
            .await
            .ok_or("no index path")?;
        let real = root.join(real);
        if real.exists() {
            copy_index(&real, &index.0.join("index"))?;
        }
        Ok(index)
    }
}

impl Index {
    pub fn file(&self) -> PathBuf {
        self.0.join("index")
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs Git, but not for ever: a project can be on a drive that no longer answers.
pub async fn run(
    cwd: &Path,
    index: Option<&Index>,
    args: &[&str],
    input: Option<&[u8]>,
    limit: usize,
) -> Result<Output, Failure> {
    let mut command = git(cwd);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index.0.join("index"));
    }
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = tokio::time::timeout(TIME, output(command, input, limit));
    output.await.map_err(|_| "Git took too long")?
}

async fn output(
    mut command: Command,
    input: Option<&[u8]>,
    limit: usize,
) -> Result<Output, Failure> {
    let mut child = command.spawn()?;
    let tree = Tree::of(&child);
    let stdin = child.stdin.take();
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let mut bytes = Vec::new();
    let write = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            let _ = stdin.write_all(input).await;
        }
    };
    let read = async {
        let mut start = (&mut stdout).take(limit as u64 + 1);
        start.read_to_end(&mut bytes).await
    };
    let (_, read) = tokio::join!(write, read);
    read?;
    let truncated = bytes.len() > limit;
    if truncated {
        child.start_kill()?;
        bytes.truncate(limit);
    }
    let status = child.wait().await?;
    tree.ended();
    Ok(Output {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        ok: status.success() || truncated,
        truncated,
    })
}

pub async fn line(cwd: &Path, args: &[&str]) -> Option<String> {
    let output = run(cwd, None, args, None, MAX_FILE_BYTES).await.ok()?;
    let text = output.text.trim_end_matches(['\n', '\r']);
    (output.ok && !text.is_empty()).then(|| text.to_owned())
}

pub async fn exists(cwd: &Path, reference: &str) -> bool {
    run(
        cwd,
        None,
        &["show-ref", "--verify", "--quiet", reference],
        None,
        0,
    )
    .await
    .is_ok_and(|output| output.ok)
}

/// Adds the untracked files to a copy of the index, so Git compares them like any other file.
async fn with_untracked(root: &Path) -> Result<Option<Index>, Failure> {
    let args = ["ls-files", "--others", "--exclude-standard", "-z"];
    let list = run(root, None, &args, None, MAX_LIST_BYTES).await?;
    // A folder with its own repository ends in a slash. Its changes belong to that repository.
    let paths: Vec<_> = list
        .text
        .split('\0')
        .filter(|path| !path.is_empty() && !path.ends_with('/'))
        .take(MAX_UNTRACKED)
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    let index = Index::copy_of(root).await?;
    let args = [
        "-c",
        "core.splitIndex=false",
        "add",
        "--intent-to-add",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ];
    let input: String = paths
        .iter()
        .map(|path| format!(":(literal){path}\0"))
        .collect();
    let added = run(root, Some(&index), &args, Some(input.as_bytes()), 0).await?;
    Ok(added.ok.then_some(index))
}

pub fn is_binary(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| BINARY.contains(&&*extension.to_string_lossy().to_lowercase()))
}

/// Reads `git diff --raw --numstat -z`.
fn parse_stats(output: &str) -> Vec<Value> {
    let mut fields = output.split('\0');
    let mut kinds = std::collections::HashMap::new();
    let mut files = Vec::new();
    while let Some(field) = fields.next() {
        if let Some(raw) = field.strip_prefix(':') {
            let status = raw.rsplit(' ').next().unwrap_or_default();
            if status.starts_with(['R', 'C']) {
                fields.next();
            }
            let kind = match status.as_bytes().first() {
                Some(b'A') => "new",
                Some(b'D') => "deleted",
                Some(b'R') if status == "R100" => "rename-pure",
                Some(b'R') => "rename-changed",
                _ => "change",
            };
            kinds.insert(fields.next().unwrap_or_default(), kind);
            continue;
        }
        let mut parts = field.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(name)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (previous, path) = if name.is_empty() {
            (fields.next(), fields.next().unwrap_or_default())
        } else {
            (None, name)
        };
        let count = |text: &str| {
            if is_binary(path) {
                0
            } else {
                text.parse::<u64>().unwrap_or(0)
            }
        };
        files.push(json!({
            "path": path,
            "previousPath": previous,
            "changeType": kinds.get(path).unwrap_or(&"change"),
            "additions": count(added),
            "deletions": count(deleted),
        }));
    }
    files
}

/// Leaves out the text of files such as PDFs that Git can take for text.
pub fn without_binary(patch: &str) -> String {
    let mut kept = String::with_capacity(patch.len());
    let mut lines = patch.split_inclusive('\n').peekable();
    let (mut header, mut skipping) = (false, false);
    while let Some(line) = lines.next() {
        if line.starts_with("diff --git ") {
            (header, skipping) = (true, false);
        } else if skipping {
            continue;
        } else if line.starts_with("@@") {
            header = false;
        } else if header
            && let Some(old) = line.strip_prefix("--- ")
            && let Some(new) = lines.peek().and_then(|next| next.strip_prefix("+++ "))
        {
            let name = |text: &str| text.trim_end().trim_matches('"').to_owned();
            let (old, new) = (name(old), name(new));
            if is_binary(if new == "/dev/null" { &old } else { &new }) {
                kept += &format!("Binary files {old} and {new} differ\n");
                skipping = true;
                continue;
            }
        }
        kept += line;
    }
    kept
}

/// Git puts the prefix before all names but those of a file that only got another name.
fn with_prefix(patch: String, prefix: &str) -> String {
    if prefix.is_empty() {
        return patch;
    }
    let mut header = false;
    let lines = patch.split_inclusive('\n').map(|line| {
        if line.starts_with("diff --git ") {
            header = true;
        } else if line.starts_with("@@") {
            header = false;
        }
        let renamed = ["rename from ", "rename to ", "copy from ", "copy to "];
        let about = renamed
            .iter()
            .find(|about| header && line.starts_with(**about));
        match about.map(|about| (about, &line[about.len()..])) {
            Some((about, name)) => match name.strip_prefix('"') {
                Some(name) => format!("{about}\"{prefix}{name}"),
                None => format!("{about}{prefix}{name}"),
            },
            None => line.to_owned(),
        }
    });
    lines.collect()
}

struct Base {
    name: Option<String>,
    commit: String,
}

/// What the current branch is compared with: the one asked for, or the usual main branch.
async fn base(root: &Path, asked: Option<&str>) -> Result<Base, Failure> {
    let mut candidates: Vec<(String, String)> = Vec::new();
    if let Some(name) = asked {
        if name.starts_with("refs/") {
            candidates.push((name.to_owned(), name.to_owned()));
        } else {
            candidates.push((name.to_owned(), format!("refs/remotes/{name}")));
            candidates.push((name.to_owned(), format!("refs/heads/{name}")));
        }
    } else if let Some(branch) = line(root, &["symbolic-ref", "--short", "-q", "HEAD"]).await {
        let configured = line(root, &["config", &format!("branch.{branch}.gh-merge-base")]).await;
        let default = line(root, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]).await;
        let default =
            default.and_then(|name| name.strip_prefix("refs/remotes/origin/").map(str::to_owned));
        for name in [
            configured,
            default,
            Some("main".into()),
            Some("master".into()),
        ]
        .into_iter()
        .flatten()
        {
            let name = name.strip_prefix("origin/").unwrap_or(&name);
            let remote = format!("origin/{name}");
            candidates.push((remote.clone(), format!("refs/remotes/{remote}")));
            if name != branch {
                candidates.push((name.to_owned(), format!("refs/heads/{name}")));
            }
        }
    }
    for (name, reference) in candidates {
        if !exists(root, &reference).await {
            continue;
        }
        let args = ["merge-base", "--end-of-options", &reference, "HEAD"];
        if let Some(commit) = line(root, &args).await {
            return Ok(Base {
                name: Some(name),
                commit,
            });
        }
        return Err("the two branches share no commit".into());
    }
    if asked.is_some() {
        return Err("the branch to compare with does not exist".into());
    }
    Ok(Base {
        name: None,
        commit: "HEAD".into(),
    })
}

/// One comparison: the numbers for each file, and the patch unless only the numbers are wanted.
async fn compare(
    root: &Path,
    index: Option<&Index>,
    commits: &[&str],
    input: &Value,
) -> Result<Value, Failure> {
    let file = &input["file"];
    // Where the repository lies in the folder that is looked at, so that all paths are those from there.
    let prefix = input["prefix"].as_str().unwrap_or_default();
    let paths: Vec<String> = [&file["path"], &file["previousPath"]]
        .into_iter()
        .filter_map(Value::as_str)
        .map(|path| format!(":(top,literal){path}"))
        .collect();
    let arguments = |extra: &[&'static str]| {
        let mut all: Vec<String> = DIFF.iter().chain(extra).map(|&text| text.into()).collect();
        all.push(format!("--src-prefix=a/{prefix}"));
        all.push(format!("--dst-prefix=b/{prefix}"));
        if input["ignoreWhitespace"] == true {
            all.push("--ignore-all-space".into());
        }
        all.extend(commits.iter().map(|&commit| commit.to_owned()));
        all.push("--".into());
        all.extend(paths.iter().cloned());
        all
    };
    let diff = async |extra: &[&'static str], limit| {
        let all = arguments(extra);
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        run(root, index, &all, None, limit).await
    };
    let stats = diff(&["--raw", "--no-abbrev", "--numstat", "-z"], MAX_LIST_BYTES).await?;
    if !stats.ok || stats.truncated {
        return Err("Git could not list the changes".into());
    }
    let files = parse_stats(&stats.text);
    let deferred = input["metadataOnly"] == true && file.is_null();
    let (mut patch, mut truncated) = (String::new(), false);
    if !deferred && !files.is_empty() {
        let limit = if file.is_null() {
            MAX_PATCH_BYTES
        } else {
            MAX_FILE_BYTES
        };
        let output = diff(&["--patch"], limit).await?;
        if !output.ok {
            return Err("Git could not read the changes".into());
        }
        patch = with_prefix(without_binary(&output.text), prefix);
        truncated = output.truncated;
        if truncated {
            patch += TRUNCATED;
        }
    }
    let hash = digest(&json!([patch, files]));
    let mut source = json!({
        "diff": patch, "diffHash": hash, "truncated": truncated, "files": files,
    });
    if deferred {
        source["patchesDeferred"] = true.into();
    }
    Ok(source)
}

fn digest(value: &Value) -> String {
    let hash = Sha256::digest(value.to_string());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A commit's parent, or the empty tree for a first commit.
async fn parent(root: &Path, commit: &str) -> Result<String, Failure> {
    if !is_object_id(commit) {
        return Err("not a commit".into());
    }
    let object = line(root, &["cat-file", "commit", commit])
        .await
        .ok_or("the commit is not here")?;
    match object
        .lines()
        .nth(1)
        .and_then(|line| line.strip_prefix("parent "))
    {
        Some(parent) => Ok(parent.to_owned()),
        None => empty_tree(root).await,
    }
}

async fn empty_tree(root: &Path) -> Result<String, Failure> {
    let output = run(
        root,
        None,
        &["hash-object", "-t", "tree", "--stdin"],
        Some(b""),
        100,
    )
    .await?;
    Ok(output.text.trim().to_owned())
}

fn merge(mut source: Value, more: Value) -> Value {
    if let (Some(source), Value::Object(more)) = (source.as_object_mut(), more) {
        source.extend(more);
    }
    source
}

pub async fn sources(root: &Path, input: &Value) -> Result<Vec<Value>, Failure> {
    let file = &input["file"];
    if let Some(commit) = input["commitSha"].as_str() {
        let commit = commit.to_lowercase();
        let parent = parent(root, &commit).await?;
        let source = compare(root, None, &[&parent, &commit], input).await?;
        let mut about = json!({
            "id": commit, "kind": "commit", "title": format!("Commit {}", &commit[..7]),
            "baseRef": parent, "headRef": commit,
        });
        let args = [
            "show",
            "-s",
            "--no-notes",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--format=%s",
            &commit,
        ];
        if let Some(subject) = line(root, &args).await {
            about["commitSubject"] = subject.trim().into();
        }
        return Ok(vec![merge(about, source)]);
    }
    let wanted = |kind: &str| {
        let asked = [&file["sourceKind"], &input["sourceKind"]]
            .into_iter()
            .find_map(Value::as_str);
        asked.is_none_or(|asked| asked == kind)
    };
    let has_commit = line(root, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_some();
    let head = if has_commit {
        "HEAD".to_owned()
    } else {
        empty_tree(root).await?
    };
    let index = with_untracked(root).await?;
    let mut found = Vec::new();
    if wanted("working-tree") {
        let source = compare(root, index.as_ref(), &[&head], input).await?;
        let about = json!({
            "id": "working-tree", "kind": "working-tree", "title": "Uncommitted",
            "baseRef": "HEAD", "headRef": null,
        });
        found.push(merge(about, source));
    }
    if wanted("branch-range") {
        let asked = input["baseRef"].as_str();
        let base = match input["mergeBase"].as_str() {
            Some(commit) if commit == "HEAD" || is_object_id(commit) => Base {
                name: asked.map(str::to_owned),
                commit: commit.to_owned(),
            },
            _ => base(root, asked).await?,
        };
        let commit = if base.commit == "HEAD" {
            &head
        } else {
            &base.commit
        };
        let source = compare(root, index.as_ref(), &[commit], input).await?;
        let branch = line(root, &["symbolic-ref", "--short", "-q", "HEAD"]).await;
        let about = json!({
            "id": "branch-range", "kind": "branch-range",
            "title": base.name.as_ref().map_or("Changes".into(), |name| format!("Changes vs {name}")),
            "baseRef": base.name, "headRef": branch.unwrap_or_else(|| "HEAD".into()),
            "mergeBase": base.commit,
        });
        found.push(merge(about, source));
    }
    Ok(found)
}

fn refused(cwd: &str, detail: &str) -> Value {
    failed(json!({
        "_tag": "GitCommandError", "operation": "review", "command": "git", "cwd": cwd,
        "detail": detail,
    }))
}

async fn repository(app: &App, cwd: &str) -> Result<Option<PathBuf>, Value> {
    if !crate::workspaces::knows(app, cwd).await {
        return Err(refused(cwd, "This folder is not in a project."));
    }
    let root = line(Path::new(cwd), &["rev-parse", "--show-toplevel"]).await;
    Ok(root.map(PathBuf::from))
}

pub async fn preview(app: &App, input: &Value, now: String) -> Result<String, Value> {
    let cwd = input["cwd"].as_str().unwrap_or_default();
    let sources = match repository(app, cwd).await? {
        Some(root) => sources(&root, input)
            .await
            .map_err(|error| refused(cwd, &error.to_string()))?,
        None => Vec::new(),
    };
    Ok(json!({ "cwd": cwd, "generatedAt": now, "sources": sources }).to_string())
}

pub async fn commits(app: &App, input: &Value) -> Result<String, Value> {
    let cwd = input["cwd"].as_str().unwrap_or_default();
    let Some(root) = repository(app, cwd).await? else {
        return Ok(json!({ "commits": [], "truncated": false }).to_string());
    };
    let wrong = |error: Failure| refused(cwd, &error.to_string());
    let base = base(&root, input["baseRef"].as_str())
        .await
        .map_err(wrong)?;
    let count = format!("--max-count={}", MAX_COMMITS + 1);
    let range = format!("{}..HEAD", base.commit);
    let args = [
        "log",
        "-z",
        "--no-notes",
        "--no-show-signature",
        "--encoding=UTF-8",
        "--format=%H%x00%s%x00%cI",
        &count,
        &range,
    ];
    let log = run(&root, None, &args, None, MAX_LIST_BYTES)
        .await
        .map_err(wrong)?;
    let fields: Vec<_> = log.text.split('\0').collect();
    let mut commits: Vec<_> = fields
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[sha, subject, at]| json!({ "sha": sha, "subject": subject, "committedAt": at }))
        .collect();
    let truncated = commits.len() > MAX_COMMITS;
    commits.truncate(MAX_COMMITS);
    Ok(json!({ "commits": commits, "truncated": truncated }).to_string())
}

/// Both versions of one file, so the panel can show the lines between the changes.
pub async fn contents(app: &App, data_dir: &Path, input: &Value) -> Result<String, Value> {
    let text = |name: &str| input[name].as_str();
    let cwd = text("cwd").unwrap_or_default();
    let wrong = |detail: &str| refused(cwd, detail);
    let root = repository(app, cwd)
        .await?
        .ok_or_else(|| wrong("This folder has no Git repository."))?;
    let at = async |commit: &str, path: &str| {
        let args = ["show", "--end-of-options", &format!("{commit}:{path}")];
        let output = run(&root, None, &args, None, MAX_FILE_BYTES)
            .await
            .map_err(|error| wrong(&error.to_string()))?;
        if !output.ok || output.truncated || output.text.contains('\0') {
            return Err(wrong("This file is too large, is not text, or is gone."));
        }
        Ok(output.text)
    };
    let (kind, change) = (text("sourceKind"), text("changeType"));
    let (old_path, new_path) = (text("oldPath").unwrap_or(""), text("newPath").unwrap_or(""));
    let head = text("headRef").unwrap_or_default();
    let old_commit = match kind {
        Some("commit") => parent(&root, head)
            .await
            .map_err(|error| wrong(&error.to_string()))?,
        Some("working-tree") => "HEAD".into(),
        _ => {
            base(&root, text("baseRef"))
                .await
                .map_err(|error| wrong(&error.to_string()))?
                .commit
        }
    };
    let old = if change == Some("new") {
        String::new()
    } else {
        at(&old_commit, old_path).await?
    };
    let new = if change == Some("deleted") {
        String::new()
    } else if kind == Some("commit") {
        at(head, new_path).await?
    } else {
        let gone = || wrong("This file is too large, is not text, or is gone.");
        let file = crate::files::readable(data_dir, &root, new_path).ok_or_else(gone)?;
        let info = tokio::fs::metadata(&file).await.map_err(|_| gone())?;
        if !info.is_file() || info.len() > MAX_FILE_BYTES as u64 {
            return Err(gone());
        }
        let bytes = tokio::fs::read(&file).await.map_err(|_| gone())?;
        if bytes.contains(&0) {
            return Err(gone());
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(json!({ "oldContents": old, "newContents": new }).to_string())
}

pub fn totals(files: &Value) -> (u64, u64) {
    let sum = |name: &str| {
        files
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| file[name].as_u64())
            .sum()
    };
    (sum("additions"), sum("deletions"))
}

/// The state of the project's files and branch. Nothing is fetched from a remote.
pub async fn status(app: &App, cwd: &str) -> Result<Value, Value> {
    let wrong = |error: Failure| refused(cwd, &error.to_string());
    let Some(root) = repository(app, cwd).await? else {
        return Ok(json!({
            "isRepo": false, "hasPrimaryRemote": false, "isDefaultRef": false, "refName": null,
            "hasWorkingTreeChanges": false,
            "workingTree": { "files": [], "insertions": 0, "deletions": 0 },
        }));
    };
    let branch = line(&root, &["symbolic-ref", "--short", "-q", "HEAD"]).await;
    let head = line(&root, &["rev-parse", "--verify", "--quiet", "HEAD"]).await;
    let default = line(&root, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]).await;
    let is_default = branch.as_deref().is_some_and(|branch| match &default {
        Some(name) => name.strip_prefix("refs/remotes/origin/") == Some(branch),
        None => matches!(branch, "main" | "master"),
    });
    let remote = line(&root, &["remote"]).await.is_some();
    let found = sources(&root, &json!({ "metadataOnly": true }))
        .await
        .map_err(wrong)?;
    let (tree, range) = (&found[0], &found[1]);
    let (insertions, deletions) = totals(&tree["files"]);
    let (branch_insertions, branch_deletions) = totals(&range["files"]);
    let files: Vec<_> = tree["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| {
            json!({
                "path": file["path"], "insertions": file["additions"],
                "deletions": file["deletions"],
            })
        })
        .collect();
    let mut status = json!({
        "isRepo": true, "hasPrimaryRemote": remote, "isDefaultRef": is_default,
        "refName": branch, "hasWorkingTreeChanges": !files.is_empty(),
        "workingTree": {
            "rootPath": root, "fileCount": files.len(), "filesDigest": digest(&json!(files)),
            "files": files,
            "insertions": insertions, "deletions": deletions,
        },
        "branchChanges": {
            "baseRef": range["baseRef"], "insertions": branch_insertions,
            "deletions": branch_deletions,
        },
    });
    if let Some(head) = head {
        status["headSha"] = head.into();
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn compares_files_without_touching_the_repository() {
        let root = std::env::temp_dir().join(format!("slop-git-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let git = async |args: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            let args = [&identity, args].concat();
            assert!(run(&root, None, &args, None, 10_000).await.unwrap().ok);
        };
        git(&["init", "-q", "-b", "main"]).await;
        std::fs::write(root.join("a b.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("old.txt"), "same\n".repeat(9)).unwrap();
        // Before the first commit everything is new.
        let first = sources(&root, &json!({})).await.unwrap();
        assert_eq!(first[0]["files"].as_array().unwrap().len(), 2);
        git(&["add", "."]).await;
        git(&["commit", "-qm", "first"]).await;
        std::fs::write(root.join("a b.txt"), "one\nthree\n").unwrap();
        std::fs::write(root.join("new.pdf"), "text\n").unwrap();
        git(&["mv", "old.txt", "moved.txt"]).await;
        let before = std::fs::read(root.join(".git/index")).unwrap();

        let input = json!({ "sourceKind": "working-tree" });
        let found = sources(&root, &input).await.unwrap();
        let files = found[0]["files"].as_array().unwrap();
        let summary: Vec<_> = files
            .iter()
            .map(|file| {
                format!(
                    "{} {} {}",
                    file["path"], file["changeType"], file["additions"]
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                r#""a b.txt" "change" 1"#,
                r#""moved.txt" "rename-pure" 0"#,
                r#""new.pdf" "new" 0"#,
            ]
        );
        let patch = found[0]["diff"].as_str().unwrap();
        assert!(patch.contains("-two\n+three\n"));
        assert!(patch.contains("Binary files /dev/null and b/new.pdf differ\n"));
        assert_eq!(before, std::fs::read(root.join(".git/index")).unwrap());

        // An option in place of a commit or branch never reaches Git as one.
        assert!(parent(&root, "--output=x").await.is_err());
        assert!(base(&root, Some("--output=x")).await.is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
