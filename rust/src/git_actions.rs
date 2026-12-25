//! Commit, push, pull and removing a worktree. The rules are those of `GitManager.ts` and
//! `GitVcsDriverCore.ts`. Making a pull request is not here yet, and says so.

use crate::branches::{Changed, change, switch};
use crate::db::Failure;
use crate::extra::process::{self, Finished, Limits};
use crate::paths;
use crate::registry::{Call, Outcome, Registry};
use crate::removals::{self, Removal};
use crate::review::line;
use crate::rpc::failed;
use crate::{App, core};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Hooks and large pushes take long, but nobody waits for ever.
const LONG: Duration = Duration::from_secs(20 * 60);
const MAX_PATCH: usize = 1024 * 1024;
const MAX_INDEX: usize = 512 * 1024 * 1024;

pub fn register(registry: &mut Registry) {
    let write = "source-control:write";
    registry.method("vcs.pull", write, |call| async move {
        let done = change(&call, "pullCurrentBranch", pull).await;
        Ok(done.map(|answer| answer.to_string()))
    });
    registry.method("vcs.removeWorktree", write, |call| async move {
        remove(call).await
    });
    registry.method("git.runStackedAction", write, |call| async move {
        run_action(call).await
    });
}

/// Git as the person runs it: with hooks, and with the network.
async fn git(cwd: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Finished, Failure> {
    git_with(cwd, args, input, None).await
}

async fn git_with(
    cwd: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    index: Option<&Path>,
) -> Result<Finished, Failure> {
    git_up_to(cwd, args, input, index, MAX_PATCH).await
}

async fn git_up_to(
    cwd: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    index: Option<&Path>,
    bytes: usize,
) -> Result<Finished, Failure> {
    let mut command = process::command("git", cwd);
    crate::files::own_repository(&mut command);
    command.args(args).env("GIT_TERMINAL_PROMPT", "0");
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let limits = Limits { time: LONG, bytes };
    let ended = process::run(command, input, limits).await?;
    ended.ok_or_else(|| "Git took too long.".into())
}

/// Runs Git and gives back its text, or why it did not work.
async fn must(
    cwd: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    what: &str,
) -> Result<String, Failure> {
    let ended = git(cwd, args, input).await?;
    if ended.code == Some(0) {
        return Ok(ended.text());
    }
    Err(why(what, &ended.error_text()).into())
}

/// The last lines of what Git said. An address in them can hold a password, which is left out.
fn why(what: &str, said: &str) -> String {
    let lines: Vec<_> = said
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let last = lines[lines.len().saturating_sub(6)..].join("\n");
    if last.is_empty() {
        return what.to_owned();
    }
    format!("{what}: {}", without_password(&last))
}

fn without_password(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|sign: char| sign == '/' || sign.is_whitespace() || sign == '\'' || sign == '"')
            .unwrap_or(after.len());
        rest = match after[..end].rfind('@') {
            Some(name) => &after[name + 1..],
            None => after,
        };
    }
    out + rest
}

async fn branch_of(cwd: &Path) -> Option<String> {
    line(cwd, &["symbolic-ref", "--short", "-q", "HEAD"]).await
}

async fn setting(cwd: &Path, name: &str) -> Option<String> {
    line(cwd, &["config", "--get", name]).await
}

/// The remote branch that a branch follows: the remote and its name there.
async fn upstream(cwd: &Path, branch: &str) -> Option<(String, String)> {
    let remote = setting(cwd, &format!("branch.{branch}.remote")).await?;
    let merge = setting(cwd, &format!("branch.{branch}.merge")).await?;
    let name = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
    Some((remote, name.to_owned()))
}

async fn pull(cwd: &Path) -> Result<Value, Failure> {
    let branch = branch_of(cwd)
        .await
        .ok_or("Cannot pull from detached HEAD.")?;
    let (remote, name) = upstream(cwd, &branch)
        .await
        .ok_or("Current branch has no upstream configured. Push with upstream first.")?;
    let head = ["rev-parse", "HEAD"];
    let before = line(cwd, &head).await;
    must(cwd, &["pull", "--ff-only"], None, "git pull failed").await?;
    let status = if before == line(cwd, &head).await {
        "skipped_up_to_date"
    } else {
        "pulled"
    };
    let upstream = if remote == "." {
        name
    } else {
        format!("{remote}/{name}")
    };
    Ok(json!({ "status": status, "refName": branch, "upstreamRef": upstream }))
}

async fn push(cwd: &Path, expected: Option<&str>) -> Result<Value, Failure> {
    let branch = branch_of(cwd).await;
    if let Some(expected) = expected
        && branch.as_deref() != Some(expected)
    {
        let place = cwd.display();
        return Err(
            format!("{expected} is no longer checked out at {place}. Nothing was pushed.").into(),
        );
    }
    let branch = branch.ok_or("Cannot push from detached HEAD.")?;
    let followed = upstream(cwd, &branch).await;
    let remotes = line(cwd, &["remote"]).await.unwrap_or_default();
    let mut other = setting(cwd, &format!("branch.{branch}.pushRemote")).await;
    if other.is_none() {
        other = setting(cwd, "remote.pushDefault").await;
    }
    let first = || {
        let origin = remotes.lines().find(|name| *name == "origin");
        origin.or(remotes.lines().next()).map(str::to_owned)
    };
    // A branch that follows the main branch, as a new one often does, gets a remote branch of its
    // own instead of adding to the main one.
    let own = match &followed {
        None => true,
        Some((remote, name)) => {
            let head = format!("refs/remotes/{remote}/HEAD");
            let main = line(cwd, &["symbolic-ref", "-q", &head]).await;
            let main = main.as_deref().and_then(|main| {
                main.rsplit_once(&format!("refs/remotes/{remote}/"))
                    .map(|(_, name)| name.to_owned())
            });
            let follows_main =
                main.map_or(matches!(&**name, "main" | "master"), |main| main == *name);
            *remote == "." || (*name != branch && follows_main)
        }
    };
    let known = followed.as_ref().filter(|(remote, _)| remote != ".");
    let remote = other
        .clone()
        .or_else(|| known.map(|(remote, _)| remote.clone()))
        .or_else(first)
        .ok_or("Cannot push because no git remote is configured for this repository.")?;
    let name = match &followed {
        Some((_, name)) if !own && other.is_none() => name.clone(),
        _ => branch.clone(),
    };
    let source = format!("refs/heads/{branch}");
    let shown = format!("{remote}/{name}");
    let to = format!("{source}:refs/heads/{name}");
    // Only the remote knows what it has. What was last seen of it can be old.
    let push = ["push", "--porcelain", "--", &remote, &to];
    let said = must(cwd, &push, None, "git push failed").await?;
    if said.lines().any(|line| line.starts_with("=\t")) {
        return Ok(json!({
            "status": "skipped_up_to_date", "branch": branch, "upstreamBranch": shown,
        }));
    }
    let follow = own && other.is_none();
    if follow {
        // A push alone does not say what to pull from.
        let to = format!("--set-upstream-to={shown}");
        must(
            cwd,
            &["branch", &to, "--", &branch],
            None,
            "The branch was pushed, but does not follow its remote branch",
        )
        .await?;
    }
    Ok(json!({
        "status": "pushed", "branch": branch, "upstreamBranch": shown, "setUpstream": follow,
    }))
}

/// A message with its first line apart.
struct Message {
    subject: String,
    body: String,
    branch: Option<String>,
}

impl Message {
    fn of(text: &str) -> Option<Self> {
        let text = text.replace("\r\n", "\n");
        let (subject, body) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
        let subject = subject.trim();
        (!subject.is_empty()).then(|| Message {
            subject: subject.to_owned(),
            body: body.trim_matches('\n').trim_end().to_owned(),
            branch: None,
        })
    }

    fn whole(&self) -> String {
        if self.body.is_empty() {
            self.subject.clone()
        } else {
            format!("{}\n\n{}", self.subject, self.body)
        }
    }
}

fn shorten(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n\n[truncated]", &text[..end])
}

/// What the settings say about how messages are written.
async fn style(app: &App, cwd: &Path) -> (String, bool) {
    let settings = app.settings.get();
    let style = &settings["sourceControlWritingStyle"];
    match style["mode"].as_str() {
        Some("conventional_commits") => ("Use Conventional Commits when generating commit subjects. Prefer the narrowest accurate type and include a scope only when it is obvious from the diff. Start the description after the colon with a lowercase word, never a proper noun or acronym, because commitlint rejects a capitalized description.".into(), true),
        Some("custom") => (style["customInstructions"].as_str().unwrap_or_default().trim().to_owned(), false),
        _ => {
            let mut parts = vec!["Follow the repository's established commit message style when examples are available.".to_owned()];
            let log = ["log", "-n", "20", "--no-merges", "--no-show-signature", "--encoding=UTF-8", "--pretty=format:%s"];
            if let Some(subjects) = line(cwd, &log).await {
                parts.push(format!("Recent commit subjects from this repository:\n{subjects}"));
            }
            let file = cwd.join("AGENTS.md");
            let small = std::fs::symlink_metadata(&file).is_ok_and(|info| info.is_file() && info.len() <= 20_000);
            if small && let Ok(own) = std::fs::read_to_string(&file) && !own.trim().is_empty() {
                parts.push(format!("Local AGENTS.md:\n{}", own.trim()));
            }
            (parts.join("\n\n"), false)
        }
    }
}

/// Staging on a copy of the index, so that looking changes nothing.
async fn stage(cwd: &Path, files: &[String], index: Option<&Path>) -> Result<(), Failure> {
    let ended = if files.is_empty() {
        git_with(cwd, &["add", "-A"], None, index).await?
    } else {
        let args = ["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"];
        git_with(cwd, &args, Some(&listed(files)), index).await?
    };
    if ended.code != Some(0) {
        return Err(why("git add failed", &ended.error_text()).into());
    }
    Ok(())
}

fn listed(files: &[String]) -> Vec<u8> {
    let all: String = files
        .iter()
        .map(|file| format!(":(top,literal){file}\0"))
        .collect();
    all.into_bytes()
}

/// What would be committed: the list of files and, for a message by a model, the patch.
async fn changes(
    cwd: &Path,
    files: &[String],
    patch: bool,
) -> Result<Option<(String, String)>, Failure> {
    let index = crate::review::Index::copy_of(cwd).await?;
    let file = index.file();
    if !files.is_empty() {
        // Only the chosen files count, not what is staged besides.
        let head = line(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"]).await;
        let start = ["read-tree", head.as_deref().unwrap_or("--empty")];
        git_with(cwd, &start, None, Some(&file)).await?;
    }
    stage(cwd, files, Some(&file)).await?;
    let mut args = vec!["diff", "--cached", "--no-ext-diff", "--name-status"];
    let list = git_with(cwd, &args, None, Some(&file))
        .await?
        .text()
        .trim()
        .to_owned();
    let merges = line(cwd, &["rev-parse", "--git-path", "MERGE_HEAD"]).await;
    if list.is_empty() && !merges.is_some_and(|path| cwd.join(path).exists()) {
        return Ok(None);
    }
    if !patch {
        return Ok(Some((list, String::new())));
    }
    args = vec![
        "diff",
        "--cached",
        "--no-ext-diff",
        "--no-color",
        "--patch",
        "--minimal",
    ];
    let patch = git_with(cwd, &args, None, Some(&file)).await?.text();
    Ok(Some((list, crate::review::without_binary(&patch))))
}

/// A message that a model writes from the changes, with a name for a branch when that is wanted.
async fn written(
    app: &App,
    cwd: &Path,
    branch: Option<&str>,
    files: &[String],
    name: bool,
) -> Result<Option<Message>, Failure> {
    let Some((list, patch)) = changes(cwd, files, true).await? else {
        return Ok(None);
    };
    let (style, conventional) = style(app, cwd).await;
    let mut keys = vec!["subject", "body"];
    let mut rules = "- subject must be imperative, <= 72 chars, and no trailing period\n- body can be empty string or short bullet points".to_owned();
    if name {
        keys.push("branch");
        rules += "\n- branch must be a short semantic git branch fragment for this change";
    }
    let style = if style.is_empty() {
        style
    } else {
        format!("\n\nAdditional instructions:\n{}", shorten(&style, 20_000))
    };
    let prompt = format!(
        "You write concise git commit messages.\nReturn a JSON object with keys: {}.\nRules:\n{rules}\n- capture the primary user-visible or developer-visible change{style}\n\nBranch: {}\n\nStaged files:\n{}\n\nStaged patch:\n{}",
        keys.join(", "),
        branch.unwrap_or("(detached)"),
        shorten(&list, 6_000),
        shorten(&patch, 40_000),
    );
    let fields: serde_json::Map<_, _> = keys
        .iter()
        .map(|key| ((*key).to_owned(), json!({ "type": "string" })))
        .collect();
    let schema = json!({ "type": "object", "additionalProperties": false, "required": keys, "properties": fields });
    let made = core::small_text(
        app,
        &app.settings.get()["sourceControlWriterModelSelection"],
        &prompt,
        &schema,
    )
    .await
    .map_err(|error| format!("The commit message could not be written: {error}"))?;
    let of = |name: &str| made[name].as_str().unwrap_or_default().trim().to_owned();
    let mut subject = of("subject")
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .trim()
        .to_owned();
    if conventional && let Some((kind, rest)) = subject.split_once(": ") {
        let word = rest
            .split(|sign: char| !sign.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        // Names such as GitHub and short forms such as API stay as they are.
        if word.starts_with(|sign: char| sign.is_ascii_uppercase())
            && word[1..].chars().all(|sign| sign.is_ascii_lowercase())
        {
            subject = format!("{kind}: {}{}", word.to_lowercase(), &rest[word.len()..]);
        }
    }
    let subject: String = subject.chars().take(72).collect();
    Ok(Some(Message {
        subject: if subject.trim().is_empty() {
            "Update project files".into()
        } else {
            subject.trim_end().to_owned()
        },
        body: of("body"),
        branch: name.then(|| of("branch")),
    }))
}

/// As `sanitizeFeatureBranchName`, with a number when the name is taken.
async fn free_name(cwd: &Path, wanted: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut name = String::new();
    for sign in wanted
        .nfd()
        .filter(|sign| !matches!(sign, '\u{300}'..='\u{36f}' | '\'' | '"' | '`'))
    {
        let sign = sign.to_ascii_lowercase();
        let sign = if sign.is_ascii_alphanumeric() || matches!(sign, '/' | '_') {
            sign
        } else {
            '-'
        };
        if !(matches!(sign, '-' | '/') && name.ends_with(sign)) {
            name.push(sign);
        }
    }
    let ends = |sign: char| matches!(sign, '/' | '_' | '-');
    let short: String = name.trim_matches(ends).chars().take(64).collect();
    let short = short.trim_end_matches(ends);
    let short = if short.is_empty() { "update" } else { short };
    let base = if short.contains('/') {
        short.to_owned()
    } else {
        format!("feature/{short}")
    };
    let list = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
    let known = line(cwd, &list).await.unwrap_or_default().to_lowercase();
    let taken = |name: &str| {
        known.lines().any(|known| {
            // Git cannot have both `a` and `a/b`.
            known == name
                || known.starts_with(&format!("{name}/"))
                || name.starts_with(&format!("{known}/"))
        })
    };
    let mut name = base.clone();
    let mut number = 2;
    while taken(&name) && number < 1000 {
        name = format!("{base}-{number}");
        number += 1;
    }
    name
}

/// Everything that is staged, by file. A file with a conflict has several lines.
async fn staged(top: &Path, index: Option<&Path>) -> Result<HashMap<Vec<u8>, Vec<u8>>, Failure> {
    let args = ["ls-files", "--stage", "-z"];
    let ended = git_up_to(top, &args, None, index, MAX_INDEX).await?;
    if ended.code != Some(0) || ended.truncated {
        return Err("What is staged could not be read.".into());
    }
    let mut files = HashMap::<_, Vec<u8>>::new();
    for entry in ended.stdout.split_inclusive(|byte| *byte == 0) {
        if let Some(tab) = entry.iter().position(|byte| *byte == b'\t') {
            let name = entry[tab + 1..entry.len() - 1].to_vec();
            files.entry(name).or_default().extend_from_slice(entry);
        }
    }
    Ok(files)
}

/// The lock that Git itself takes before it changes an index.
struct IndexLock(PathBuf);

impl IndexLock {
    fn take(index: &Path) -> Result<Self, Failure> {
        let mut lock = index.as_os_str().to_owned();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        match std::fs::File::create_new(&lock) {
            Ok(_) => Ok(IndexLock(lock)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(format!(
                "Another Git command is changing this repository, or one that ended early left {}. Nothing was committed.",
                lock.display()
            )
            .into()),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What was staged before a commit and right after its own staging, to undo only the latter.
struct Staging {
    index: PathBuf,
    /// A folder beside the index, for the copies.
    copies: PathBuf,
    head: Option<String>,
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.copies);
    }
}

async fn head_of(cwd: &Path) -> Option<String> {
    line(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"]).await
}

impl Staging {
    /// Stages for a commit. Nobody else can stage or change the branch meanwhile, so what differs
    /// between the two copies is the work of this commit alone.
    async fn begin(cwd: &Path, files: &[String], expected: Option<&str>) -> Result<Self, Failure> {
        let index = line(cwd, &["rev-parse", "--git-path", "index"])
            .await
            .ok_or("no index path")?;
        let index = cwd.join(index);
        let index = paths::real(&index).unwrap_or(index);
        let _lock = IndexLock::take(&index)?;
        let copies = index.with_file_name(format!("slop-index-{}", crate::time::uuid()));
        std::fs::create_dir(&copies)?;
        let staging = Staging {
            copies,
            head: head_of(cwd).await,
            index,
        };
        let next = staging.copies.join("next");
        if staging.index.exists() {
            crate::review::copy_index(&staging.index, &staging.before())?;
            crate::review::copy_index(&staging.index, &next)?;
        } else {
            let empty = ["read-tree", "--empty"];
            git_with(cwd, &empty, None, Some(&staging.before())).await?;
        }
        stage(cwd, files, Some(&next)).await?;
        still_on(cwd, expected).await?;
        crate::review::copy_index(&next, &staging.after())?;
        std::fs::rename(&next, &staging.index)?;
        Ok(staging)
    }

    fn before(&self) -> PathBuf {
        self.copies.join("before")
    }

    fn after(&self) -> PathBuf {
        self.copies.join("after")
    }

    /// Puts back what was staged before. What something else staged since stays.
    async fn undo(&self, cwd: &Path) -> Result<(), Failure> {
        let _lock = IndexLock::take(&self.index)?;
        // On another branch, the index from before would undo the change of branch.
        if head_of(cwd).await != self.head {
            return Ok(());
        }
        let top = line(cwd, &["rev-parse", "--show-toplevel"])
            .await
            .ok_or("no top folder")?;
        let (top, before) = (Path::new(&top), self.before());
        let after = staged(top, Some(&self.after())).await?;
        let now = staged(top, None).await?;
        let mut records = Vec::new();
        for (name, entry) in after.iter().chain(&now) {
            let (then, here) = (after.get(name), now.get(name));
            if then == here {
                continue;
            }
            // Mode 0 takes a file out. It wants an id as well, but any one will do.
            let id = entry.split(|byte| *byte == b' ').nth(1).unwrap_or_default();
            records.extend_from_slice(&[b"0 ", id, b"\t", name, b"\0"].concat());
            records.extend_from_slice(here.map_or(&[], Vec::as_slice));
        }
        if !records.is_empty() {
            let args = ["update-index", "-z", "--index-info"];
            let ended = git_with(top, &args, Some(&records), Some(&before)).await?;
            if ended.code != Some(0) {
                return Err(why("git update-index failed", &ended.error_text()).into());
            }
        }
        Ok(std::fs::rename(&before, &self.index)?)
    }
}

/// A person or an agent can change the branch at any moment.
async fn still_on(cwd: &Path, expected: Option<&str>) -> Result<(), Failure> {
    match expected {
        Some(expected) if branch_of(cwd).await.as_deref() != Some(expected) => {
            let place = cwd.display();
            Err(
                format!("{expected} is no longer checked out at {place}. Nothing was committed.")
                    .into(),
            )
        }
        _ => Ok(()),
    }
}

async fn commit(
    cwd: &Path,
    message: &Message,
    files: &[String],
    expected: Option<&str>,
) -> Result<Option<String>, Failure> {
    still_on(cwd, expected).await?;
    if changes(cwd, files, false).await?.is_none() {
        return Ok(None);
    }
    let staging = Staging::begin(cwd, files, expected).await?;
    let done = async {
        // As late as possible: from here to the commit someone could still change the branch.
        still_on(cwd, expected).await?;
        let whole = message.whole();
        let mut args = vec!["commit", "--cleanup=whitespace", "-m", &whole];
        let mut input = None;
        if !files.is_empty() {
            args.extend(["--only", "--pathspec-from-file=-", "--pathspec-file-nul"]);
            input = Some(listed(files));
        }
        let ended = git(cwd, &args, input.as_deref()).await?;
        if ended.code == Some(0) {
            return Ok(());
        }
        // A hook often says why on its normal output.
        let said = format!("{}\n{}", ended.text(), ended.error_text());
        Err(why("git commit failed", &said).into())
    }
    .await;
    if let Err(error) = done {
        // What the person had staged comes back, or a refused commit would leave everything staged.
        if let Err(error) = staging.undo(cwd).await {
            eprintln!("what was staged before a commit could not be put back: {error}");
        }
        return Err(error);
    }
    line(cwd, &["rev-parse", "HEAD"])
        .await
        .map(Some)
        .ok_or_else(|| "The new commit was not found.".into())
}

/// Tells the window how far an action is.
struct Told<'a> {
    call: &'a Call,
    phase: Option<&'static str>,
    made: Option<String>,
}

impl Told<'_> {
    async fn say(&self, kind: &str, more: Value) {
        let mut event = json!({
            "actionId": self.call.payload["actionId"], "cwd": self.call.payload["cwd"],
            "action": self.call.payload["action"], "kind": kind,
        });
        core::merge_fields(&mut event, &more);
        if let Some(branch) = &self.made
            && matches!(kind, "phase_started" | "action_failed")
        {
            event["createdBranch"] = json!(branch);
        }
        self.call.reply.chunk(&event.to_string()).await;
    }

    async fn begin(&mut self, phase: &'static str, label: &str) {
        self.phase = Some(phase);
        self.say("phase_started", json!({ "phase": phase, "label": label }))
            .await;
    }
}

async fn run_action(call: Call) -> Outcome {
    let action = call.text("action");
    let wants_commit = matches!(&*action, "commit" | "commit_push");
    let wants_push = matches!(&*action, "push" | "commit_push");
    let cwd = call.text("cwd");
    let refused = |detail: &str| {
        failed(json!({
            "_tag": "GitManagerError", "operation": "runStackedAction", "cwd": cwd, "detail": detail,
            "message": format!("Git manager failed in runStackedAction: {detail}"),
        }))
    };
    if !wants_commit && !wants_push {
        return Ok(Err(refused(
            "The Rust server cannot make pull requests yet.",
        )));
    }
    let new_branch = call.payload["featureBranch"] == true;
    if new_branch && !wants_commit {
        return Ok(Err(refused(
            "Feature-branch checkout is only supported for commit actions.",
        )));
    }
    let mut told = Told {
        call: &call,
        phase: None,
        made: None,
    };
    let wanted = [
        (new_branch, "branch"),
        (wants_commit, "commit"),
        (wants_push, "push"),
    ];
    let phases: Vec<_> = wanted
        .iter()
        .filter(|(yes, _)| *yes)
        .map(|(_, name)| *name)
        .collect();
    told.say("action_started", json!({ "phases": phases }))
        .await;
    // Only another branch changes the files under a thread that works here.
    let operation = if new_branch {
        "runStackedAction"
    } else {
        "runStackedAction only"
    };
    let done = change(&call, operation, async |cwd| {
        steps(&call, &mut told, cwd, wants_commit, wants_push).await
    })
    .await;
    match done {
        Ok(result) => {
            told.say("action_finished", json!({ "result": result }))
                .await;
            Ok(Ok("null".to_owned()))
        }
        Err(cause) => {
            let said = cause["error"]["detail"]
                .as_str()
                .unwrap_or("The action failed.")
                .to_owned();
            told.say("action_failed", json!({ "phase": told.phase, "message": format!("Git manager failed in runStackedAction: {said}") })).await;
            Ok(Err(refused(&said)))
        }
    }
}

async fn steps(
    call: &Call,
    told: &mut Told<'_>,
    cwd: &Path,
    wants_commit: bool,
    wants_push: bool,
) -> Result<Value, Failure> {
    let expected = call.payload["expectedBranch"].as_str();
    let branch = branch_of(cwd).await;
    let new_branch = call.payload["featureBranch"] == true;
    if wants_push && branch.is_none() && !new_branch {
        return Err("Cannot push from detached HEAD.".into());
    }
    if let Some(expected) = expected
        && branch.as_deref() != Some(expected)
    {
        return Err(format!(
            "{expected} is no longer checked out at {}. Nothing was changed.",
            cwd.display()
        )
        .into());
    }
    let files: Vec<String> = call.payload["filePaths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut message = Message::of(&call.text("commitMessage"));
    let mut branch_step = json!({ "status": "skipped_not_requested" });
    if new_branch {
        told.begin("branch", "Preparing feature branch...").await;
        if message.is_none() {
            message = written(&call.app, cwd, branch.as_deref(), &files, true).await?;
        } else if changes(cwd, &files, false).await?.is_none() {
            message = None;
        }
        let Some(message) = &message else {
            return Err(
                "Cannot create a feature branch because there are no changes to commit.".into(),
            );
        };
        let name = free_name(
            cwd,
            message
                .branch
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&message.subject),
        )
        .await;
        if branch_of(cwd).await != branch {
            return Err(
                "Another branch was checked out in the meantime. Nothing was changed.".into(),
            );
        }
        if line(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"])
            .await
            .is_some()
        {
            must(
                cwd,
                &["branch", "--", &name],
                None,
                "git branch create failed",
            )
            .await?;
            switch(cwd, &name).await?;
        } else {
            must(
                cwd,
                &["checkout", "-b", &name, "--"],
                None,
                "git checkout failed",
            )
            .await?;
        }
        told.made = Some(name.clone());
        branch_step = json!({ "status": "created", "name": name });
    }
    let expected = expected.filter(|_| !new_branch);
    let mut commit_step = json!({ "status": "skipped_not_requested" });
    if wants_commit {
        if message.is_none() {
            told.begin("commit", "Generating commit message...").await;
            message = written(&call.app, cwd, branch.as_deref(), &files, false).await?;
        }
        let mut made = None;
        if let Some(message) = &message {
            told.begin("commit", "Committing...").await;
            made = commit(cwd, message, &files, expected).await?.map(
                |sha| json!({ "status": "created", "commitSha": sha, "subject": message.subject }),
            );
        }
        commit_step = made.unwrap_or_else(|| json!({ "status": "skipped_no_changes" }));
    }
    let mut push_step = json!({ "status": "skipped_not_requested" });
    if wants_push {
        told.begin("push", "Pushing...").await;
        push_step = push(cwd, expected).await?;
    }
    let mut result = json!({
        "action": call.payload["action"], "branch": branch_step, "commit": commit_step, "push": push_step,
        "pr": { "status": "skipped_not_requested" },
    });
    result["toast"] = toast(&result);
    Ok(result)
}

/// What the window says at the end.
fn toast(result: &Value) -> Value {
    let short = result["commit"]["commitSha"]
        .as_str()
        .map(|sha| &sha[..sha.len().min(7)]);
    let part = short.map(|sha| format!(" {sha}")).unwrap_or_default();
    let mut out = if result["push"]["status"] == "pushed" {
        let to = result["push"]["upstreamBranch"]
            .as_str()
            .unwrap_or_default();
        json!({ "title": format!("Pushed{part} to {to}"), "cta": { "kind": "none" } })
    } else if result["commit"]["status"] == "created" {
        let push = json!({ "kind": "run_action", "label": "Push", "action": { "kind": "push" } });
        let next = if result["action"] == "commit" {
            push
        } else {
            json!({ "kind": "none" })
        };
        json!({ "title": format!("Committed{part}"), "cta": next })
    } else {
        json!({ "title": "Done", "cta": { "kind": "none" } })
    };
    if let Some(subject) = result["commit"]["subject"]
        .as_str()
        .filter(|_| out["title"] != "Done")
    {
        let mut short: String = subject.chars().take(72).collect();
        if short != subject {
            short = format!("{}...", short.chars().take(69).collect::<String>());
        }
        out["description"] = json!(short);
    }
    out
}

/// Removes the folder of a worktree that no thread and no project uses any more.
async fn remove(call: Call) -> Outcome {
    let (cwd, asked) = (call.text("cwd"), call.text("path"));
    let (app, force) = (call.app.clone(), call.payload["force"] == true);
    let (from, folder) = (cwd.clone(), asked.clone());
    // Once begun it goes on to its end, also when the window that asked is closed.
    let work = tokio::spawn(async move { remove_folder(&app, &from, &folder, force).await });
    let done = match work.await {
        Ok(done) => done,
        Err(error) => Err(error.into()),
    };
    call.app.shared::<Changed>().tell();
    Ok(done.map(|()| "null".to_owned()).map_err(|error| {
        let detail = error.to_string();
        failed(json!({
            "_tag": "GitCommandError", "operation": "GitVcsDriver.removeWorktree",
            "command": "git worktree remove", "cwd": cwd, "detail": detail,
            "message": format!("Git command failed in GitVcsDriver.removeWorktree ({cwd}): {detail}"),
        }))
    }))
}

async fn remove_folder(app: &App, cwd: &str, asked: &str, force: bool) -> Result<(), Failure> {
    if !crate::workspaces::knows(app, cwd).await {
        return Err("This folder is not in a project.".into());
    }
    let cwd = paths::from_client(cwd);
    let target = paths::tidy(&cwd.join(paths::from_client(asked)));
    if paths::is_network(&target.to_string_lossy()) {
        return Err("A folder on another computer is not removed.".into());
    }
    let data_dir = app.identity.data_dir.to_path_buf();
    let _alone = removals::alone().await;
    let folder = data_dir.clone();
    let left = tokio::task::spawn_blocking(move || removals::take_up(&folder)).await?;
    if left.stuck.iter().any(|folder| is_same(folder, &target)) {
        return Err(format!(
            "failed to delete '{}': a program still uses it",
            target.display()
        )
        .into());
    }
    let Some(target) = paths::real(&target) else {
        // Someone removed it already, so Git only has to forget it.
        must(
            &cwd,
            &["worktree", "prune"],
            None,
            "git worktree prune failed",
        )
        .await?;
        return Ok(());
    };
    let _reserved = crate::reservations::alone(&target).await;
    let folder = target.clone();
    let used = app.db.read(move |tx| used_by(tx, &folder)).await?;
    if let Some(used) = used {
        return Err(used.into());
    }
    let not_one = || format!("fatal: '{}' is not a working tree", target.display());
    // The file `.git` of a worktree names its records, and those name the worktree. Both must agree.
    if !target.join(".git").is_file() {
        return Err(not_one().into());
    }
    let place = async |folder: &Path, what: &str| -> Option<PathBuf> {
        let said = line(folder, &["rev-parse", what]).await?;
        paths::real(&folder.join(said))
    };
    let common = place(&target, "--git-common-dir")
        .await
        .ok_or_else(not_one)?;
    let records = place(&target, "--absolute-git-dir")
        .await
        .ok_or_else(not_one)?;
    let back = std::fs::read_to_string(records.join("gitdir")).unwrap_or_default();
    let back = records.join(back.trim());
    let same = place(&cwd, "--git-common-dir").await.as_ref() == Some(&common)
        && records.parent() == Some(&common.join("worktrees"))
        && back.parent().and_then(paths::real).as_ref() == Some(&target);
    if !same {
        return Err(not_one().into());
    }
    match std::fs::read_to_string(records.join("locked")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Ok(reason) if !reason.trim().is_empty() => {
            return Err(format!(
                "fatal: cannot remove a locked working tree, lock reason: {}",
                reason.trim()
            )
            .into());
        }
        _ => return Err("fatal: cannot remove a locked working tree".into()),
    }
    if !force {
        let list = [
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ];
        if records.join("modules").exists() {
            return Err(
                "fatal: working trees containing submodules cannot be moved or removed".into(),
            );
        }
        if !must(&target, &list, None, "git status failed")
            .await?
            .is_empty()
        {
            return Err(format!(
                "fatal: '{}' contains modified or untracked files, use --force to delete it",
                target.display()
            )
            .into());
        }
    }
    // It goes away whole or not at all: a program that still uses a file in it on Windows stops the
    // first step. Git for Windows would also follow links out of the folder, and Rust does not.
    let mut removal = Removal::begin(&data_dir, &target, &records)?;
    removal
        .put_aside()
        .map_err(|error| format!("failed to delete '{}': {error}", target.display()))?;
    let (git_dir, gone) = (
        format!("--git-dir={}", common.display()),
        target.to_string_lossy().into_owned(),
    );
    let args = [&*git_dir, "worktree", "remove", "--force", "--", &*gone];
    if let Err(error) = must(&common, &args, None, "git worktree remove failed").await {
        removal.put_back()?;
        return Err(error);
    }
    tokio::task::spawn_blocking(move || {
        removal.is_forgotten();
        removal.delete()
    })
    .await?
    .map_err(|error| {
        format!("The worktree is removed, but some of its files are left: {error}").into()
    })
}

/// Whether a path from a client names a folder that is not there now.
fn is_same(folder: &Path, asked: &Path) -> bool {
    let name = |path: &Path| path.file_name().map(|name| name.to_ascii_lowercase());
    name(folder) == name(asked)
        && asked.parent().and_then(paths::real).as_deref() == folder.parent()
}

/// Who still needs a folder, in words for the person.
fn used_by(tx: &rusqlite::Connection, folder: &Path) -> Result<Option<String>, Failure> {
    let within = |path: &str| {
        let path = paths::tidy(&paths::from_client(path));
        !paths::is_network(&path.to_string_lossy())
            && paths::real(&path).unwrap_or(path).starts_with(folder)
    };
    let mut projects = tx.prepare(
        "SELECT title, workspace_root FROM projection_projects WHERE deleted_at IS NULL",
    )?;
    let mut rows = projects.query([])?;
    while let Some(row) = rows.next()? {
        if within(&row.get::<_, String>(1)?) {
            return Ok(Some(format!(
                "The worktree is still used by the project \"{}\".",
                row.get::<_, String>(0)?
            )));
        }
    }
    let mut threads = tx.prepare(
        "SELECT json_extract(payload_json, '$.worktreePath') FROM orchestration_v2_projection_threads
         WHERE deleted_at IS NULL AND json_extract(payload_json, '$.worktreePath') IS NOT NULL",
    )?;
    let mut rows = threads.query([])?;
    while let Some(row) = rows.next()? {
        if within(&row.get::<_, String>(0)?) {
            return Ok(Some("The worktree is still used by a thread.".to_owned()));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place(PathBuf);

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn sh(cwd: &Path, args: &[&str]) -> String {
        must(cwd, args, None, "git")
            .await
            .unwrap()
            .trim()
            .to_owned()
    }

    /// A repository with one commit and a remote beside it.
    async fn repository() -> (Place, PathBuf) {
        let place = Place(std::env::temp_dir().join(crate::time::uuid()));
        let (work, remote) = (place.0.join("work"), place.0.join("remote.git"));
        std::fs::create_dir_all(&work).unwrap();
        sh(
            &place.0,
            &["init", "-q", "--bare", "-b", "main", "remote.git"],
        )
        .await;
        sh(&work, &["init", "-q", "-b", "main"]).await;
        sh(&work, &["config", "user.name", "t"]).await;
        sh(&work, &["config", "user.email", "t@example.invalid"]).await;
        sh(
            &work,
            &["remote", "add", "origin", &remote.to_string_lossy()],
        )
        .await;
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        sh(&work, &["add", "."]).await;
        sh(&work, &["commit", "-qm", "first"]).await;
        (place, work)
    }

    #[tokio::test]
    async fn commits_only_the_chosen_files() {
        let (_place, work) = repository().await;
        for name in ["a.txt", "b [1].txt", "c.txt"] {
            std::fs::write(work.join(name), "new\n").unwrap();
        }
        sh(&work, &["add", "c.txt"]).await;
        let message = Message::of("Change b\r\n\r\n  why\n").unwrap();
        assert_eq!(message.whole(), "Change b\n\n  why");
        let files = ["b [1].txt".to_owned()];
        let sha = commit(&work, &message, &files, Some("main")).await.unwrap();
        assert_eq!(sha.unwrap(), sh(&work, &["rev-parse", "HEAD"]).await);
        let shown = sh(&work, &["show", "--name-only", "--format=%B"]).await;
        assert_eq!(shown, "Change b\n\n  why\n\n\nb [1].txt");
        // The others are as they were: one staged, one not.
        assert_eq!(
            sh(&work, &["status", "--porcelain"]).await,
            "M a.txt\nA  c.txt"
        );
        assert!(
            commit(&work, &message, &files, None)
                .await
                .unwrap()
                .is_none()
        );
        assert!(commit(&work, &message, &[], Some("other")).await.is_err());
    }

    #[tokio::test]
    async fn keeps_what_another_folder_staged_meanwhile() {
        let (_place, work) = repository().await;
        std::fs::create_dir(work.join("in")).unwrap();
        for name in ["in/b.txt", "in/both.txt", "a.txt"] {
            std::fs::write(work.join(name), "b\n").unwrap();
        }
        let inside = work.join("in");
        let staging = Staging::begin(&inside, &[], None).await.unwrap();
        std::fs::write(work.join("c.txt"), "c\n").unwrap();
        std::fs::write(work.join("in/both.txt"), "more\n").unwrap();
        sh(&work, &["add", "c.txt", "in/both.txt"]).await;
        staging.undo(&inside).await.unwrap();
        let shown = sh(&work, &["status", "--porcelain", "-uall"]).await;
        assert_eq!(shown, "M a.txt\nA  c.txt\nA  in/both.txt\n?? in/b.txt");
        assert_eq!(sh(&work, &["show", ":in/both.txt"]).await, "more");
    }

    #[tokio::test]
    async fn leaves_the_index_of_another_branch_alone() {
        let (_place, work) = repository().await;
        sh(&work, &["checkout", "-q", "-b", "other"]).await;
        std::fs::write(work.join("a.txt"), "other\n").unwrap();
        std::fs::write(work.join("only.txt"), "other\n").unwrap();
        sh(&work, &["add", "."]).await;
        sh(&work, &["commit", "-qm", "other"]).await;
        sh(&work, &["checkout", "-q", "main"]).await;
        std::fs::write(work.join("new.txt"), "new\n").unwrap();
        let staging = Staging::begin(&work, &[], Some("main")).await.unwrap();
        // Another window changes the branch before the commit.
        sh(&work, &["checkout", "-q", "other"]).await;
        assert!(still_on(&work, Some("main")).await.is_err());
        staging.undo(&work).await.unwrap();
        // Only what was new is still staged, and nothing of `other` is undone.
        let shown = sh(&work, &["status", "--porcelain"]).await;
        assert_eq!(shown, "A  new.txt");
        drop(staging);
        let left = std::fs::read_dir(work.join(".git")).unwrap().flatten();
        assert!(!left.into_iter().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("slop-index") || name.ends_with(".lock")
        }));
    }

    #[tokio::test]
    async fn waits_for_no_other_git_command() {
        let (_place, work) = repository().await;
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        let lock = work.join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let message = Message::of("b").unwrap();
        assert!(commit(&work, &message, &[], None).await.is_err());
        assert!(lock.exists());
        std::fs::remove_file(lock).unwrap();
        assert_eq!(sh(&work, &["status", "--porcelain"]).await, "?? b.txt");
    }

    #[tokio::test]
    async fn goes_on_only_with_removals_that_were_written_down() {
        let (place, work) = repository().await;
        let data = place.0.join("data");
        let place = paths::real(&place.0).unwrap();
        let tree = place.join("archive");
        let path = tree.to_string_lossy().into_owned();
        sh(&work, &["worktree", "add", "-q", &path]).await;
        // Someone else's folder with such a name.
        let other = place.join("archive.removing-12345678");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("mine.txt"), "mine").unwrap();
        let records = paths::real(&work.join(".git/worktrees/archive")).unwrap();
        let cut_short = || {
            let removal = Removal::begin(&data, &tree, &records).unwrap();
            removal.put_aside().unwrap();
            assert!(!tree.exists());
        };
        let open = || std::fs::read_dir(data.join("removals")).unwrap().count();

        cut_short();
        let left = removals::take_up(&data);
        assert!(tree.join("a.txt").exists() && left.files.is_empty() && open() == 0);

        // Git forgot it already, so only the rest of its files has to go.
        cut_short();
        sh(&work, &["worktree", "prune"]).await;
        let left = removals::take_up(&data);
        assert_eq!((left.files.len(), open()), (1, 1));
        left.files[0].delete().unwrap();
        assert_eq!((left.stuck.len(), open()), (0, 0));

        // What has the name by now is something else.
        sh(&work, &["worktree", "add", "-q", "-f", &path, "archive"]).await;
        cut_short();
        let aside = std::fs::read_dir(&place).unwrap().flatten();
        let aside: Vec<_> = aside
            .map(|entry| entry.path())
            .filter(|path| path.to_string_lossy().contains(".removing-") && *path != other)
            .collect();
        std::fs::write(aside[0].join(".git"), "gitdir: elsewhere").unwrap();
        assert!(removals::take_up(&data).files.is_empty() && open() == 0);
        assert!(aside[0].join("a.txt").exists() && other.join("mine.txt").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_refused_commit_leaves_the_index_alone() {
        use std::os::unix::fs::PermissionsExt;
        let (_place, work) = repository().await;
        let hook = work.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho no such luck; exit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        let message = Message::of("b").unwrap();
        let error = commit(&work, &message, &[], None).await.unwrap_err();
        assert!(error.to_string().contains("no such luck"), "{error}");
        assert_eq!(sh(&work, &["status", "--porcelain"]).await, "?? b.txt");
    }

    #[tokio::test]
    async fn pushes_a_branch_to_its_own_name_and_pulls() {
        let (place, work) = repository().await;
        let first = push(&work, None).await.unwrap();
        assert_eq!(
            (&first["status"], &first["setUpstream"]),
            (&json!("pushed"), &json!(true))
        );
        assert_eq!(
            push(&work, None).await.unwrap()["status"],
            "skipped_up_to_date"
        );
        // Someone deleted it there, which this repository has not seen.
        let remote = place.0.join("remote.git");
        sh(&remote, &["update-ref", "-d", "refs/heads/main"]).await;
        assert_eq!(push(&work, None).await.unwrap()["status"], "pushed");
        // A new branch that follows the main one must not add to it.
        sh(
            &work,
            &["checkout", "-q", "-b", "mine", "--track", "origin/main"],
        )
        .await;
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        commit(&work, &Message::of("b").unwrap(), &[], None)
            .await
            .unwrap();
        let second = push(&work, Some("mine")).await.unwrap();
        assert_eq!(second["upstreamBranch"], "origin/mine");
        assert_eq!(sh(&remote, &["log", "--format=%s", "main"]).await, "first");
        assert_eq!(
            sh(&remote, &["log", "-1", "--format=%s", "mine"]).await,
            "b"
        );
        assert_eq!(pull(&work).await.unwrap()["status"], "skipped_up_to_date");
        sh(&work, &["reset", "-q", "--hard", "HEAD~1"]).await;
        let pulled = pull(&work).await.unwrap();
        assert_eq!(
            (&pulled["status"], &pulled["upstreamRef"]),
            (&json!("pulled"), &json!("origin/mine"))
        );
    }

    #[tokio::test]
    async fn names_a_branch_that_is_free() {
        let (_place, work) = repository().await;
        assert_eq!(
            free_name(&work, "Füge 'Dinge' hinzu!").await,
            "feature/fuge-dinge-hinzu"
        );
        sh(&work, &["branch", "fix/a"]).await;
        assert_eq!(free_name(&work, "fix/a").await, "fix/a-2");
        assert_eq!(free_name(&work, "ß").await, "feature/update");
    }

    #[test]
    fn leaves_passwords_out() {
        let said =
            "fatal: unable to access 'https://me:secret@example.com/a.git/': no\nsee http://x.y/z";
        assert_eq!(
            why("git push failed", said),
            "git push failed: fatal: unable to access 'https://example.com/a.git/': no\nsee http://x.y/z"
        );
    }
}
