//! What each turn changed. A checkpoint is a commit of the whole project folder that only a hidden
//! Git ref points at, taken before the first turn and after each one. The person's branch, index
//! and files are never touched.

use crate::db::Failure;
use crate::files::git;
use crate::registry::{Call, Outcome, Registry};
use crate::review::{Index, Output, TRUNCATED, is_binary, line, run, without_binary};
use crate::rpc::failed;
use base64::Engine;
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const REFS: &str = "refs/t3/orchestration-v2/checkpoints";
const MAX_DIFF: usize = 10_000_000;
const MAX_LIST: usize = 16 * 1024 * 1024;
const DIFF: [&str; 10] = [
    "-c",
    "diff.relative=false",
    "-c",
    "diff.suppressBlankEmpty=false",
    "diff",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
    "--src-prefix=a/",
];
/// Windows has a limit for the length of a command.
const MAX_ARGUMENTS: usize = 24_000;

pub fn register(registry: &mut Registry) {
    let read = "orchestration:read";
    registry.method("orchestration.getTurnDiff", read, |call| async move {
        let from = call.payload["fromTurnCount"].as_i64().unwrap_or(0);
        answer(&call, from, "TurnDiff", "Failed to load turn diff").await
    });
    registry.method("orchestration.getFullThreadDiff", read, |call| async move {
        answer(
            &call,
            0,
            "FullThreadDiff",
            "Failed to load full thread diff",
        )
        .await
    });
}

async fn answer(call: &Call, from: i64, name: &str, wrong: &str) -> Outcome {
    let thread = call.text("threadId");
    let to = call.payload["toTurnCount"].as_i64().unwrap_or(0);
    let ignore_space = call.payload["ignoreWhitespace"] != false;
    let mut answer = json!({ "threadId": thread, "fromTurnCount": from, "toTurnCount": to });
    let found = if from == to {
        Ok((String::new(), None))
    } else {
        let context = call
            .app
            .db
            .read(move |connection| Context::read(connection, &thread))
            .await?;
        turns(&context, from, to, ignore_space).await
    };
    match found {
        Ok((diff, repositories)) => {
            answer["diff"] = diff.into();
            if let Some(repositories) = repositories {
                answer["repositories"] = repositories.into();
            }
            Ok(Ok(answer.to_string()))
        }
        Err(error) => {
            eprintln!("The changes of a turn could not be read: {error}");
            let tag = format!("OrchestrationGet{name}Error");
            Ok(Err(failed(json!({ "_tag": tag, "message": wrong }))))
        }
    }
}

struct Scope {
    id: String,
    root: bool,
    cwd: PathBuf,
    label: Option<String>,
    /// Set for a repository inside the project, which has its own checkpoints.
    repository: Option<String>,
}

struct Checkpoint {
    scope: String,
    run: Option<String>,
    ordinal: i64,
    turn: Option<i64>,
    status: String,
    reference: String,
}

struct Context {
    scopes: Vec<Scope>,
    checkpoints: Vec<Checkpoint>,
    /// Runs that have ended, so that they are turns with changes.
    ended: HashSet<String>,
}

impl Context {
    fn read(connection: &Connection, thread: &str) -> Result<Self, Failure> {
        let ended = connection
            .prepare_cached(
                "SELECT run_id FROM orchestration_v2_projection_runs WHERE thread_id = ?1
                 AND status IN ('completed', 'interrupted', 'cancelled', 'failed')",
            )?
            .query_map([thread], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let scopes = connection
            .prepare_cached(
                "SELECT scope_id, kind, json_extract(payload_json, '$.cwd'),
                        json_extract(payload_json, '$.label'),
                        json_extract(payload_json, '$.repositoryPath')
                 FROM orchestration_v2_projection_checkpoint_scopes WHERE thread_id = ?1
                 ORDER BY ordinal_within_parent, scope_id",
            )?
            .query_map([thread], |row| {
                Ok(Scope {
                    id: row.get(0)?,
                    root: row.get::<_, String>(1)? == "root_run",
                    cwd: row.get::<_, String>(2)?.into(),
                    label: row.get(3)?,
                    repository: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let checkpoints = connection
            .prepare_cached(
                "SELECT scope_id, run_id, ordinal_within_scope, app_run_ordinal, status,
                        json_extract(payload_json, '$.ref')
                 FROM orchestration_v2_projection_checkpoints WHERE thread_id = ?1
                 ORDER BY scope_id, ordinal_within_scope",
            )?
            .query_map([thread], |row| {
                Ok(Checkpoint {
                    scope: row.get(0)?,
                    run: row.get(1)?,
                    ordinal: row.get(2)?,
                    turn: row.get(3)?,
                    status: row.get(4)?,
                    reference: row.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Context {
            scopes,
            checkpoints,
            ended,
        })
    }

    fn is_turn(&self, checkpoint: &Checkpoint) -> bool {
        checkpoint.turn.is_some()
            && checkpoint
                .run
                .as_ref()
                .is_some_and(|run| self.ended.contains(run))
    }

    /// Folders in this one with their own checkpoints. Their changes are shown there.
    fn inside(&self, scope: &Scope) -> Vec<String> {
        let folders = self
            .scopes
            .iter()
            .filter(|other| other.repository.is_some());
        let inner = folders.filter_map(|other| other.cwd.strip_prefix(&scope.cwd).ok());
        inner
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .filter(|path| !path.is_empty())
            .collect()
    }
}

/// The hidden ref of a checkpoint, the same as the original gives it.
pub fn reference(scope_id: &str, ordinal: i64) -> String {
    let hash = &crate::assets::hex(&Sha256::digest(scope_id))[..32];
    let folder = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash);
    format!("{REFS}/{folder}/ordinal/{ordinal}")
}

async fn commit_of(cwd: &Path, reference: &str) -> Option<String> {
    let commit = format!("{reference}^{{commit}}");
    line(
        cwd,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ],
    )
    .await
}

type Changes = (String, Option<Vec<Value>>);

async fn turns(
    context: &Context,
    from: i64,
    to: i64,
    ignore_space: bool,
) -> Result<Changes, Failure> {
    let mut all = context.checkpoints.iter();
    let last = all
        .find(|one| {
            context.is_turn(one)
                && one.turn == Some(to)
                && matches!(&*one.status, "ready" | "missing")
        })
        .ok_or("this turn has no checkpoint")?;
    let scope = context.scopes.iter().find(|scope| scope.id == last.scope);
    let scope = scope.ok_or("this turn has no folder")?;
    let mut patch = String::new();
    if last.status == "ready" {
        let first = start(context, scope, last, from).await?;
        let first = first.ok_or("the start of this turn is gone")?;
        let compare = Compare {
            cwd: &scope.cwd,
            from: first,
            to: last.reference.clone(),
            without: context.inside(scope),
        };
        patch = compare.patch(ignore_space, MAX_DIFF).await?;
    }
    if context
        .scopes
        .iter()
        .all(|scope| scope.repository.is_none())
    {
        return Ok((patch, None));
    }
    let mut left = MAX_DIFF.saturating_sub(patch.len());
    let mut repositories = Vec::new();
    for inner in &context.scopes {
        let Some(path) = &inner.repository else {
            continue;
        };
        let ready: Vec<_> = context
            .checkpoints
            .iter()
            .filter(|one| one.scope == inner.id && one.status == "ready")
            .filter(|one| (from..=to).contains(&one.ordinal))
            .collect();
        // Only turns that changed it are stored, each with the state before it.
        let end = ready.iter().rfind(|one| one.run.is_some());
        let (Some(first), Some(end)) = (ready.first(), end) else {
            continue;
        };
        if first.ordinal == end.ordinal || left <= TRUNCATED.len() {
            continue;
        }
        let compare = Compare {
            cwd: &inner.cwd,
            from: first.reference.clone(),
            to: end.reference.clone(),
            without: context.inside(inner),
        };
        // One repository that was moved or removed does not hide the others.
        let diff = compare.patch(ignore_space, left).await.unwrap_or_default();
        if diff.is_empty() {
            continue;
        }
        left = left.saturating_sub(diff.len());
        let name = inner.cwd.file_name().unwrap_or_default().to_string_lossy();
        let relative = inner.cwd.strip_prefix(&scope.cwd).unwrap_or(&inner.cwd);
        repositories.push(json!({
            "name": inner.label.clone().unwrap_or_else(|| name.into_owned()),
            "repositoryPath": path, "diff": diff,
            "relativePath": relative.to_string_lossy().replace('\\', "/"),
        }));
    }
    Ok((patch, Some(repositories)))
}

/// The checkpoint that a turn, or the whole thread, started from.
async fn start(
    context: &Context,
    scope: &Scope,
    last: &Checkpoint,
    from: i64,
) -> Result<Option<String>, Failure> {
    let there = async |one: &Checkpoint| {
        one.status == "ready" || commit_of(&scope.cwd, &one.reference).await.is_some()
    };
    let same = |one: &&Checkpoint| one.scope == last.scope && one.status != "stale";
    if from == 0 {
        let root = context.scopes.iter().find(|scope| scope.root);
        let first = reference(&root.ok_or("the thread has no folder")?.id, 0);
        if commit_of(&scope.cwd, &first).await.is_some() {
            return Ok(Some(first));
        }
    } else {
        // One turn starts where the checkpoint before it ended, also if that run was stopped.
        let before = |one: &&Checkpoint| same(one) && one.ordinal == last.ordinal - 1;
        if last.turn == Some(from + 1)
            && let Some(before) = context.checkpoints.iter().find(before)
            && there(before).await
        {
            return Ok(Some(before.reference.clone()));
        }
        let turn = |one: &&Checkpoint| {
            context.is_turn(one) && one.status == "ready" && one.turn == Some(from)
        };
        if let Some(one) = context.checkpoints.iter().find(turn) {
            return Ok(Some(one.reference.clone()));
        }
    }
    for one in context.checkpoints.iter().filter(same) {
        let ended = one
            .run
            .as_ref()
            .is_none_or(|run| context.ended.contains(run));
        let fits = if from == 0 {
            one.ordinal > 0
        } else {
            one.turn == Some(from) && one.run.is_some()
        };
        if ended && fits && one.ordinal < last.ordinal && there(one).await {
            return Ok(Some(one.reference.clone()));
        }
    }
    Ok(None)
}

/// A file with its name before, and the lines added and removed.
struct File {
    path: String,
    before: Option<String>,
    added: u64,
    removed: u64,
}

struct Compare<'a> {
    cwd: &'a Path,
    from: String,
    to: String,
    /// Folders to leave out.
    without: Vec<String>,
}

impl Compare<'_> {
    async fn diff(
        &self,
        extra: &[&str],
        files: Option<&[String]>,
        limit: usize,
    ) -> Result<Output, Failure> {
        let mut args: Vec<String> = DIFF.iter().map(|&text| text.to_owned()).collect();
        args.push("--dst-prefix=b/".to_owned());
        args.extend(extra.iter().map(|&text| text.to_owned()));
        let start = self.turn_start().await.unwrap_or_else(|| self.from.clone());
        args.push(format!("{start}^{{commit}}"));
        args.push(format!("{}^{{commit}}", self.to));
        args.push("--".into());
        match files {
            Some(files) => args.extend(files.iter().map(|file| format!(":(top,literal){file}"))),
            None => args.push(":(top)".into()),
        }
        let left_out = self.without.iter();
        args.extend(left_out.map(|path| format!(":(exclude,literal){path}")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run(self.cwd, None, &args, None, limit).await?;
        if !output.ok {
            return Err("Git could not compare the checkpoints".into());
        }
        Ok(output)
    }

    /// A checkpoint after another branch was chosen has a second parent: the checkpoint before it
    /// with that change applied, which is where the turn started.
    async fn turn_start(&self) -> Option<String> {
        let second = format!("{}^2", self.to);
        let args = ["rev-parse", "--verify", "--quiet", "--end-of-options"];
        let start = line(self.cwd, &[&args[..], &[&second]].concat()).await?;
        let from = format!("{start}^2");
        let from = line(self.cwd, &[&args[..], &[&from]].concat()).await?;
        (Some(from) == commit_of(self.cwd, &self.from).await).then_some(start)
    }

    async fn files(&self, ignore_space: bool) -> Result<Vec<File>, Failure> {
        let space = if ignore_space {
            "--ignore-all-space"
        } else {
            "--no-color"
        };
        let output = self
            .diff(&["--numstat", "-z", space], None, MAX_LIST)
            .await?;
        let own = self.own_files().await;
        let mut fields = output.text.split('\0');
        let mut files = Vec::new();
        while let Some(field) = fields.next() {
            let mut parts = field.splitn(3, '\t');
            let (Some(added), Some(removed), Some(name)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (before, path) = if name.is_empty() {
                (fields.next(), fields.next().unwrap_or_default())
            } else {
                (None, name)
            };
            let is_own = |own: &HashSet<String>| {
                own.contains(path) || before.is_some_and(|before| own.contains(before))
            };
            if own.as_ref().is_some_and(|own| !is_own(own)) {
                continue;
            }
            let count = |text: &str| {
                if is_binary(path) {
                    0
                } else {
                    text.parse().unwrap_or(0)
                }
            };
            files.push(File {
                path: path.to_owned(),
                before: before.map(str::to_owned),
                added: count(added),
                removed: count(removed),
            });
        }
        files.sort_by(|one, other| one.path.cmp(&other.path));
        Ok(files)
    }

    /// Files that this computer changed, when the branch moved in between. What a pull brought in
    /// is not the work of the turn. Nothing means every file counts.
    async fn own_files(&self) -> Option<HashSet<String>> {
        let start = self.turn_start().await;
        let start = start.as_ref().unwrap_or(&self.from);
        let parent = async |commit: &str| {
            let first = format!("{commit}^1");
            line(
                self.cwd,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    "--end-of-options",
                    &first,
                ],
            )
            .await
        };
        let (old, new) = (parent(start).await?, parent(&self.to).await?);
        if old == new {
            return None;
        }
        let list = async |args: &[&str], input: Option<&[u8]>, split: char| {
            let output = run(self.cwd, None, args, input, MAX_LIST).await.ok()?;
            let lines = output.text.split(split).filter(|line| !line.is_empty());
            (output.ok && !output.truncated).then(|| lines.map(str::to_owned).collect::<Vec<_>>())
        };
        let taken = line(self.cwd, &["show", "-s", "--format=%ct", start]).await?;
        let (since, range) = (format!("--max-age={taken}"), format!("{old}..{new}"));
        let recent = list(&["rev-list", &since, &range], None, '\n').await?;
        let not_remote = ["rev-list", &since, &range, "--not", "--remotes"];
        let not_remote: HashSet<_> = list(&not_remote, None, '\n').await?.into_iter().collect();
        let log = [
            "log",
            "--walk-reflogs",
            "--max-count=1000",
            "--format=%H %gs",
            "HEAD",
        ];
        let log = list(&log, None, '\n').await.unwrap_or_default();
        let made: HashSet<&str> = log
            .iter()
            .filter_map(|line| line.split_once(' '))
            .filter(|(_, reason)| !is_move(reason))
            .map(|(commit, _)| commit)
            .collect();
        let own: String = recent
            .iter()
            .filter(|commit| not_remote.contains(*commit) || made.contains(commit.as_str()))
            .map(|commit| format!("{commit}\n"))
            .collect();
        let names = ["--name-only", "-z", "--no-renames", "--no-ext-diff"];
        let diff = ["-c", "diff.relative=false", "diff"];
        let log = ["-c", "log.showSignature=false", "log", "--format=", "--cc"];
        let back = format!("{new}..{old}");
        let (start, end) = (
            format!("{start}^{{commit}}"),
            format!("{}^{{commit}}", self.to),
        );
        let mut files: HashSet<String> = HashSet::new();
        files.extend(list(&[&diff[..], &names, &[&old, &start]].concat(), None, '\0').await?);
        files.extend(list(&[&diff[..], &names, &[&new, &end]].concat(), None, '\0').await?);
        files.extend(list(&[&log[..], &names, &[&back]].concat(), None, '\0').await?);
        if !own.is_empty() {
            let args = [&log[..], &names, &["--no-walk=unsorted", "--stdin"]].concat();
            files.extend(list(&args, Some(own.as_bytes()), '\0').await?);
        }
        Some(files)
    }

    /// The changes as text, at most this many bytes of it.
    async fn patch(&self, ignore_space: bool, most: usize) -> Result<String, Failure> {
        let mut extra = vec!["--patch"];
        if ignore_space {
            extra.push("--ignore-all-space");
        }
        let parts = if self.own_files().await.is_some() {
            let files = self.files(ignore_space).await?;
            in_parts(
                files
                    .into_iter()
                    .flat_map(|file| file.before.into_iter().chain([file.path])),
            )
        } else {
            vec![Vec::new()]
        };
        let mut patch = String::new();
        for part in &parts {
            let files = (!part.is_empty()).then_some(part.as_slice());
            let left = most.saturating_sub(patch.len());
            let output = self.diff(&extra, files, left).await?;
            patch += &without_binary(&output.text);
            if output.truncated {
                let end = patch.floor_char_boundary(most - TRUNCATED.len());
                patch.truncate(end);
                patch += TRUNCATED;
                break;
            }
        }
        Ok(patch)
    }
}

/// Whether a line of the reflog only moved the branch to a commit that was already there.
fn is_move(reason: &str) -> bool {
    let reason = reason.to_lowercase();
    let word = reason.split([':', ' ']).next().unwrap_or_default();
    let in_steps = |step: &str| reason.contains(&format!("({step}): "));
    matches!(
        word,
        "" | "checkout" | "reset" | "branch" | "clone" | "fetch"
    ) || ["start", "finish", "abort", "reset"]
        .into_iter()
        .any(in_steps)
        || (matches!(word, "merge" | "pull" | "rebase" | "cherry-pick")
            && reason.ends_with(": fast-forward"))
}

fn in_parts(files: impl Iterator<Item = String>) -> Vec<Vec<String>> {
    let (mut parts, mut length) = (Vec::<Vec<String>>::new(), usize::MAX);
    for file in files {
        if length.saturating_add(file.len()) > MAX_ARGUMENTS {
            parts.push(Vec::new());
            length = 0;
        }
        length += file.len() + 16;
        if let Some(part) = parts.last_mut() {
            part.push(file);
        }
    }
    parts
}

/// A new checkpoint, for the core to store.
#[allow(dead_code)] // For the turns, which are written on the other branch.
#[derive(Debug)]
pub struct Captured {
    pub reference: String,
    /// `ready`, or `missing` for a folder without Git.
    pub status: &'static str,
    /// Since the checkpoint before it: `{ path, kind, additions, deletions }`.
    pub files: Vec<Value>,
}

/// Whether a checkpoint is there already.
#[allow(dead_code)] // For the turns, which are written on the other branch.
pub async fn has(cwd: &Path, scope_id: &str, ordinal: i64) -> bool {
    commit_of(cwd, &reference(scope_id, ordinal))
        .await
        .is_some()
}

/// Takes a checkpoint of a folder. Ordinal 0 is the state before the first turn, and each turn has
/// the next one.
#[allow(dead_code)] // For the turns, which are written on the other branch.
pub async fn capture(cwd: &Path, scope_id: &str, ordinal: i64) -> Result<Captured, Failure> {
    let reference = reference(scope_id, ordinal);
    let captured = |status, files| Captured {
        reference: reference.clone(),
        status,
        files,
    };
    let inside = line(cwd, &["rev-parse", "--is-inside-work-tree"]).await;
    if inside.as_deref() != Some("true") {
        return Ok(captured("missing", Vec::new()));
    }
    let index = Index::copy_of(cwd).await?;
    let options = [
        "-c",
        "core.splitIndex=false",
        "-c",
        "core.ignorestat=false",
        "-c",
        "core.safecrlf=false",
        "-c",
        "sparse.expectFilesOutsideOfPatterns=false",
        "-c",
        "core.longpaths=true",
        "-c",
        "advice.addEmbeddedRepo=false",
    ];
    let add = [&options[..], &["add", "--all", "--", "."]].concat();
    if !run(cwd, Some(&index), &add, None, 0).await?.ok {
        return Err("Git could not read the files for a checkpoint".into());
    }
    let tree = run(cwd, Some(&index), &["write-tree"], None, 100).await?;
    let tree = tree.text.trim().to_owned();
    if tree.is_empty() {
        return Err("Git could not store the files for a checkpoint".into());
    }
    let head = line(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"]).await;
    let message = format!("t3 checkpoint ref={reference}");
    let mut command = git(cwd);
    command.args(["commit-tree", &tree, "-m", &message]);
    if let Some(head) = &head {
        command.args(["-p", head]);
    }
    for who in ["AUTHOR", "COMMITTER"] {
        command.env(format!("GIT_{who}_NAME"), "Slop Factory");
        command.env(
            format!("GIT_{who}_EMAIL"),
            "t3code@users.noreply.github.com",
        );
    }
    let output = command.output().await?;
    let commit = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if commit.is_empty()
        || !run(cwd, None, &["update-ref", &reference, &commit], None, 0)
            .await?
            .ok
    {
        return Err("Git could not store a checkpoint".into());
    }
    let before = self::reference(scope_id, ordinal - 1);
    if ordinal == 0 || commit_of(cwd, &before).await.is_none() {
        return Ok(captured("ready", Vec::new()));
    }
    let compare = Compare {
        cwd,
        from: before,
        to: reference.clone(),
        without: Vec::new(),
    };
    let files = compare.files(false).await?;
    let files = files.iter().map(|file| {
        json!({
            "path": file.path, "kind": "modified",
            "additions": file.added, "deletions": file.removed,
        })
    });
    Ok(captured("ready", files.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_refs_as_the_original_does() {
        assert_eq!(
            reference("checkpoint-scope:thread:lab-thread:name:root", 3),
            "refs/t3/orchestration-v2/checkpoints/Mjc2NDAyODgzYTI4OTFjNWZkMGYzNzk4ZTg5YTQ2MmI/ordinal/3"
        );
        assert!(is_move("checkout: moving from a to b") && is_move("pull: Fast-forward"));
        assert!(!is_move("commit (amend): x") && !is_move("pull --rebase (pick): x"));
    }

    fn context(root: &Path) -> Context {
        let scope = |id: &str, cwd: PathBuf, repository: Option<&str>| Scope {
            id: id.into(),
            root: repository.is_none(),
            cwd,
            label: None,
            repository: repository.map(str::to_owned),
        };
        let one = |ordinal: i64| Checkpoint {
            scope: "s".into(),
            run: (ordinal > 0).then(|| format!("r{ordinal}")),
            ordinal,
            turn: (ordinal > 0).then_some(ordinal),
            status: "ready".into(),
            reference: reference("s", ordinal),
        };
        Context {
            scopes: vec![scope("s", root.to_owned(), None)],
            checkpoints: (0..=3).map(one).collect(),
            ended: ["r1".into(), "r2".into()].into(),
        }
    }

    #[tokio::test]
    async fn keeps_each_turn_apart_and_leaves_the_repository_alone() {
        let root = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir_all(root.join("sub")).unwrap();
        assert_eq!(capture(&root, "s", 0).await.unwrap().status, "missing");
        let git = async |args: &[&str]| {
            let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
            let args = [&identity, args].concat();
            assert!(
                run(&root, None, &args, None, 10_000).await.unwrap().ok,
                "{args:?}"
            );
        };
        git(&["init", "-q", "-b", "main"]).await;
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        // Works before the first commit too.
        capture(&root, "s", 0).await.unwrap();
        git(&["add", "a.txt"]).await;
        git(&["commit", "-qm", "first"]).await;
        let index = std::fs::read(root.join(".git/index")).unwrap();
        std::fs::write(root.join("sub/new.txt"), "x\ny\n").unwrap();
        std::fs::write(root.join("paper.pdf"), "text\n").unwrap();
        let first = capture(&root, "s", 1).await.unwrap();
        assert_eq!(
            json!(first.files),
            json!([
                { "path": "paper.pdf", "kind": "modified", "additions": 0, "deletions": 0 },
                { "path": "sub/new.txt", "kind": "modified", "additions": 2, "deletions": 0 },
            ])
        );
        std::fs::write(root.join("a.txt"), "one \ntwo\n").unwrap();
        capture(&root, "s", 2).await.unwrap();
        assert_eq!(index, std::fs::read(root.join(".git/index")).unwrap());

        let context = context(&root);
        let (one, none) = turns(&context, 0, 1, true).await.unwrap();
        assert!(one.contains("Binary files /dev/null and b/paper.pdf differ") && none.is_none());
        assert!(!one.contains("two"));
        let (two, _) = turns(&context, 1, 2, true).await.unwrap();
        assert!(two.contains("+two") && !two.contains("-one") && !two.contains("new.txt"));
        let (exact, _) = turns(&context, 1, 2, false).await.unwrap();
        assert!(exact.contains("-one"));
        // The third run has not ended.
        assert!(turns(&context, 2, 3, true).await.is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn leaves_out_what_a_pull_brought_in() {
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
        git(&base, &["clone", "-q", "far", "near"]).await;
        capture(&near, "s", 1).await.unwrap();
        std::fs::write(far.join("theirs.txt"), "theirs\n").unwrap();
        git(&far, &["add", "."]).await;
        git(&far, &["commit", "-qm", "theirs"]).await;
        git(&near, &["pull", "-q"]).await;
        std::fs::write(near.join("mine.txt"), "mine\n").unwrap();
        git(&near, &["add", "."]).await;
        git(&near, &["commit", "-qm", "mine"]).await;
        let turn = capture(&near, "s", 2).await.unwrap();
        let names: Vec<_> = turn.files.iter().map(|file| file["path"].clone()).collect();
        assert_eq!(names, ["mine.txt"]);
        let (patch, _) = turns(&context(&near), 1, 2, true).await.unwrap();
        assert!(patch.contains("+mine") && !patch.contains("theirs"));
        std::fs::remove_dir_all(base).unwrap();
    }
}
