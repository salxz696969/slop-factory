//! Projects that begin as a copy of a repository, or as a new one with only a name. The originals are
//! `ProjectCloneTracker.ts`, `SourceControlRepositoryService.ts` and `ManagedProjectFolders.ts`.

use super::projects;
use crate::config::ConfigParts;
use crate::db::Failure;
use crate::extra::process::Tree;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::{App, files, paths, time};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::{oneshot, watch};

/// So long a finished clone stays in the list, so that the window can say it.
const DONE_STAYS: Duration = Duration::from_secs(30);
/// Git says nothing while it waits for the network, so after this the last speed is not true any more.
const STALLS: Duration = Duration::from_secs(20);
const MOST_NAMES: usize = 100;

struct Clone {
    /// As the windows see it. The address in it has no password.
    shown: Value,
    /// What Git gets. It never leaves the server.
    address: String,
    folder: PathBuf,
    /// Ends Git when it is sent or dropped.
    stop: Option<oneshot::Sender<()>>,
}

pub struct Clones {
    all: Mutex<Vec<Clone>>,
    changes: watch::Sender<u64>,
}

impl Clones {
    fn all(&self) -> MutexGuard<'_, Vec<Clone>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn list(&self) -> String {
        let all: Vec<Value> = self.all().iter().map(|clone| clone.shown.clone()).collect();
        json!(all).to_string()
    }

    fn tell(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    /// Changes what is shown of a clone. `started` tells a second try from the first.
    fn change(&self, id: &str, started: &Value, fields: Value) {
        let sequence = *self.changes.borrow() + 1;
        if let Some(clone) = self
            .all()
            .iter_mut()
            .find(|clone| clone.shown["projectId"] == id && clone.shown["startedAt"] == *started)
            && let (Some(shown), Value::Object(fields)) = (clone.shown.as_object_mut(), fields)
        {
            shown.extend(fields);
            shown.insert("sequence".into(), json!(sequence));
        }
        self.tell();
    }
}

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    let clones = Arc::new(Clones {
        all: Mutex::default(),
        changes: watch::Sender::new(0),
    });
    registry.share(clones);
    config.add(|app, _, config| {
        config["newProjectsRoot"] = json!(named_root(app).to_string_lossy());
    });
    let write = "source-control:write";
    registry.lasting("projectClone.start", write, start);
    registry.lasting("projectClone.cancel", write, |call| async move {
        let applied = cancel(&call.app, &call.text("projectId")).await;
        Ok(Ok(json!({ "applied": applied }).to_string()))
    });
    registry.lasting("projectClone.retry", write, retry);
    registry.method(
        "subscribeProjectClones",
        "orchestration:read",
        |call| async move {
            let clones = call.app.shared::<Clones>();
            let mut changes = clones.changes.subscribe();
            loop {
                changes.borrow_and_update();
                if !call.reply.chunk(&clones.list()).await || changes.changed().await.is_err() {
                    return Ok(Ok("null".to_owned()));
                }
            }
        },
    );
    registry.lasting("projects.createNew", "orchestration:operate", create_new);
}

fn refused(operation: &str, detail: &str) -> Value {
    failed(json!({
        "_tag": "SourceControlRepositoryError",
        "operation": operation,
        "provider": "unknown",
        "detail": detail,
        "message": detail,
    }))
}

/// An address without the name and password in it.
fn without_password(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_owned();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => address.to_owned(),
    }
}

/// The same for each address in a line that Git printed.
fn line_without_passwords(line: &str) -> String {
    let clean = |word: &str| match word.find(|sign: char| sign.is_ascii_alphabetic()) {
        Some(at) if word.contains("://") => {
            format!("{}{}", &word[..at], without_password(&word[at..]))
        }
        _ => word.to_owned(),
    };
    line.split(' ').map(clean).collect::<Vec<_>>().join(" ")
}

/// What a line of Git says about how far it is: the part of the work, percent and speed.
fn progress(line: &str) -> Option<(&'static str, Option<u8>, Option<String>)> {
    let line = line.trim();
    let stages = [
        ("remote: Enumerating objects", "counting"),
        ("remote: Counting objects", "counting"),
        ("remote: Compressing objects", "counting"),
        ("Receiving objects", "receiving"),
        ("Resolving deltas", "resolving"),
        ("Updating files", "checkout"),
        ("Checking out files", "checkout"),
        ("Filtering content", "checkout"),
    ];
    let (_, stage) = stages.iter().find(|(start, _)| line.starts_with(start))?;
    let percent = line
        .split_once('%')
        .and_then(|(before, _)| before.rsplit([' ', ':']).next()?.parse::<u8>().ok())
        .map(|percent| percent.min(100));
    let detail = line
        .split_once(')')
        .map(|(_, rest)| {
            let rest = rest.trim_start_matches([',', ' ']);
            let rest = rest.trim_end_matches("done.").trim_end_matches([',', ' ']);
            rest.chars().take(200).collect::<String>()
        })
        .filter(|detail| percent.is_some() && !detail.is_empty());
    Some((stage, percent, detail))
}

/// A folder that is not there or empty, with a folder around it.
async fn destination(asked: &str) -> Result<PathBuf, &'static str> {
    let path = paths::from_client(asked);
    let path = paths::tidy(&std::path::absolute(&path).unwrap_or(path));
    let (Some(parent), Some(_)) = (path.parent(), path.file_name()) else {
        return Err("Choose a folder for the repository.");
    };
    if path.exists() {
        let mut entries = tokio::fs::read_dir(&path)
            .await
            .map_err(|_| "Destination path already exists and is not a directory.")?;
        if !matches!(entries.next_entry().await, Ok(None)) {
            return Err("Destination path already exists and is not empty.");
        }
    } else if !parent.exists() && tokio::fs::create_dir_all(parent).await.is_err() {
        return Err("The folder for the repository could not be made.");
    }
    Ok(path)
}

async fn start(call: Call) -> Outcome {
    let no = |detail: &str| Ok(Err(refused("cloneRepository", detail)));
    if !call.session.allows("orchestration:operate") {
        return no("This connection cannot add projects.");
    }
    let address = call.text("remoteUrl").trim().to_owned();
    if address.is_empty() {
        return no("Enter a repository path or clone URL before cloning.");
    }
    let folder = match destination(&call.text("destinationPath")).await {
        Ok(folder) => folder,
        Err(detail) => return no(detail),
    };
    let clones = call.app.shared::<Clones>();
    let runs = |clone: &Clone| clone.folder == folder && clone.shown["phase"] == "running";
    if clones.all().iter().any(runs) {
        return no("A clone into this destination is already in progress.");
    }
    let root = folder.to_string_lossy().into_owned();
    let input = json!({
        "type": "project.create", "commandId": format!("clone:{}", call.text("projectId")),
        "projectId": call.text("projectId"), "title": call.text("title"), "workspaceRoot": root,
        "createWorkspaceRootIfMissing": true,
    });
    let id = match projects::change(&call.app, input).await? {
        Ok(_) => call.text("projectId"),
        // The project of a clone that failed still has its empty folder.
        Err(("ProjectConflictError", _)) => {
            let root = paths::plain(folder.clone()).to_string_lossy().into_owned();
            let known = call
                .app
                .db
                .read(move |db| projects::taken(db, &root, ""))
                .await?;
            known.unwrap_or_default()
        }
        Err((_, message)) => return no(&message),
    };
    let shown = json!({
        "projectId": id, "remoteUrl": without_password(&address), "destinationPath": paths::plain(folder.clone()),
        "repository": null, "endedAt": null, "error": null,
    });
    let answer = json!({
        "projectId": id, "cwd": shown["destinationPath"], "remoteUrl": shown["remoteUrl"], "repository": null,
    });
    let clone = Clone {
        shown,
        address,
        folder: folder.clone(),
        stop: None,
    };
    {
        let mut all = clones.all();
        all.retain(|known| known.folder != folder && known.shown["projectId"] != *id);
        all.push(clone);
    }
    run(&call.app, &id);
    Ok(Ok(answer.to_string()))
}

/// Starts Git for a clone that is in the list.
fn run(app: &App, id: &str) {
    let clones = app.shared::<Clones>();
    let (stop, stopped) = oneshot::channel();
    // Two tries within a millisecond would have the same time.
    let started = json!(time::now());
    let (address, folder) = {
        let mut all = clones.all();
        let Some(clone) = all.iter_mut().find(|clone| clone.shown["projectId"] == id) else {
            return;
        };
        clone.stop = Some(stop);
        for (name, value) in [
            ("phase", json!("running")),
            ("stage", json!("connecting")),
            ("percent", Value::Null),
            ("detail", Value::Null),
            ("stalled", json!(false)),
            ("error", Value::Null),
            ("startedAt", started.clone()),
            ("endedAt", Value::Null),
            ("sequence", json!(*clones.changes.borrow() + 1)),
        ] {
            clone.shown[name] = value;
        }
        (clone.address.clone(), clone.folder.clone())
    };
    clones.tell();
    let id = id.to_owned();
    tokio::spawn(async move {
        let told = |fields: Value| clones.change(&id, &started, fields);
        let outcome = tokio::select! {
            outcome = clone(&address, &folder, &told) => outcome,
            _ = stopped => return,
        };
        let mut end = json!({ "endedAt": time::now(), "stalled": false });
        match outcome {
            Ok(()) => (end["phase"], end["percent"]) = (json!("done"), json!(100)),
            Err(problem) => {
                let problem: String = problem.chars().take(1000).collect();
                (end["phase"], end["error"]) = (json!("failed"), json!(problem));
            }
        }
        let done = end["phase"] == "done";
        told(end);
        if done {
            tokio::time::sleep(DONE_STAYS).await;
            clones.all().retain(|clone| {
                clone.shown["projectId"] != *id || clone.shown["startedAt"] != started
            });
            clones.tell();
        }
    });
}

/// Runs Git, and says how far it is.
async fn clone(address: &str, folder: &Path, told: &impl Fn(Value)) -> Result<(), String> {
    let failed = || "The repository could not be cloned.".to_owned();
    let (parent, name) = folder.parent().zip(folder.file_name()).ok_or_else(failed)?;
    let mut command = files::git(parent);
    command
        .args(["clone", "--progress", "--", address])
        .arg(name)
        .env("GIT_PROGRESS_DELAY", "0")
        // English, so that the lines can be read.
        .env("LANGUAGE", "C")
        .env_remove("GIT_NO_LAZY_FETCH")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("Git could not be started. {error}"))?;
    let tree = Tree::of(&child);
    let mut last: Vec<String> = Vec::new();
    if let Some(stream) = child.stderr.take() {
        read_lines(stream, &mut last, told).await;
    }
    let status = child.wait().await.map_err(|_| failed())?;
    tree.ended();
    match status.success() {
        true => Ok(()),
        false if last.is_empty() => Err(failed()),
        false => Err(last.join(" ")),
    }
}

/// Reads what Git prints. Progress is told, and the last four other lines are kept for a failure.
async fn read_lines(
    mut stream: impl AsyncRead + Unpin,
    last: &mut Vec<String>,
    told: &impl Fn(Value),
) {
    let mut held: Vec<u8> = Vec::new();
    let mut buffer = vec![0; 8192];
    let mut stalled = false;
    loop {
        let count = match tokio::time::timeout(STALLS, stream.read(&mut buffer)).await {
            Ok(Ok(count)) if count > 0 => count,
            Ok(_) => break,
            Err(_) => {
                if !std::mem::replace(&mut stalled, true) {
                    told(json!({ "stalled": true }));
                }
                continue;
            }
        };
        stalled = false;
        held.extend_from_slice(&buffer[..count]);
        let mut newest = None;
        while let Some(end) = held.iter().position(|byte| matches!(byte, b'\r' | b'\n')) {
            let line: Vec<u8> = held.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line).trim().to_owned();
            match progress(&line) {
                Some(found) => newest = Some(found),
                None if line.is_empty() || line.starts_with("Cloning into") => {}
                None => {
                    last.push(line_without_passwords(&line));
                    let extra = last.len().saturating_sub(4);
                    last.drain(..extra);
                }
            }
        }
        // A line without an end does not fill the memory.
        if held.len() > 64 * 1024 {
            held.clear();
        }
        // Of all that came at once only the newest says something.
        if let Some((stage, percent, detail)) = newest {
            told(json!({ "stage": stage, "percent": percent, "detail": detail, "stalled": false }));
        }
    }
}

/// Removes what a clone left behind. The empty folder stays, because it belongs to the project.
async fn discard(folder: &Path) -> Result<(), &'static str> {
    if let Ok(mut entries) = tokio::fs::read_dir(folder).await {
        let mut names = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            names.push(entry.file_name());
        }
        if !names.is_empty() && !names.iter().any(|name| name == ".git") {
            return Err("Destination path contains files that are not from the clone.");
        }
    }
    for _ in 0..6 {
        let gone = match tokio::fs::remove_dir_all(folder).await {
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            Ok(()) => true,
        };
        if gone && tokio::fs::create_dir_all(folder).await.is_ok() {
            return Ok(());
        }
        // Git may still be closing its files.
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("The partial clone could not be removed.")
}

async fn cancel(app: &App, id: &str) -> bool {
    let clones = app.shared::<Clones>();
    let (stop, folder, started) = {
        let mut all = clones.all();
        let running = |clone: &&mut Clone| {
            clone.shown["projectId"] == id && clone.shown["phase"] == "running"
        };
        let Some(clone) = all.iter_mut().find(running) else {
            return false;
        };
        (
            clone.stop.take(),
            clone.folder.clone(),
            clone.shown["startedAt"].clone(),
        )
    };
    let Some(stop) = stop else { return false };
    // Git was done just now, so its files stay.
    if stop.send(()).is_err() {
        return false;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = discard(&folder).await;
    let end = json!({ "phase": "cancelled", "endedAt": time::now(), "stalled": false });
    clones.change(id, &started, end);
    true
}

/// Its project was removed, so nobody waits for the clone. Half of a repository does not stay behind.
pub async fn forget(app: &App, id: &str) {
    let clones = app.shared::<Clones>();
    cancel(app, id).await;
    clones.all().retain(|clone| clone.shown["projectId"] != id);
    clones.tell();
}

async fn retry(call: Call) -> Outcome {
    let clones = call.app.shared::<Clones>();
    let id = call.text("projectId");
    let folder = {
        let all = clones.all();
        let ended = |clone: &&Clone| {
            clone.shown["projectId"] == *id
                && (clone.shown["phase"] == "failed" || clone.shown["phase"] == "cancelled")
        };
        all.iter().find(ended).map(|clone| clone.folder.clone())
    };
    let Some(folder) = folder else {
        return Ok(Ok(json!({ "applied": false }).to_string()));
    };
    if let Err(detail) = discard(&folder).await {
        return Ok(Err(refused("discardClone", detail)));
    }
    run(&call.app, &id);
    Ok(Ok(json!({ "applied": true }).to_string()))
}

/// Where projects go that have only a name: beside the folder with the data.
fn named_root(app: &App) -> PathBuf {
    let data = &app.identity.data_dir;
    data.parent().unwrap_or(data).join("projects")
}

/// The name of a folder for a project: small letters, digits and lines between them.
fn folder_name(name: &str) -> String {
    let mut out = String::new();
    for letter in name.to_lowercase().chars() {
        let letter = match letter {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ė' | 'ę' => 'e',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' => 'n',
            'ò'..='ö' | 'ō' => 'o',
            'ù'..='ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            letter => letter,
        };
        if letter.is_ascii_alphanumeric() {
            out.push(letter);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(64);
    let out = out.trim_end_matches('-');
    let number = |name: &str| {
        out.strip_prefix(name)
            .is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9']))
    };
    match out {
        "" => "project".into(),
        "con" | "prn" | "aux" | "nul" => format!("{out}-project"),
        _ if number("com") || number("lpt") => format!("{out}-project"),
        _ => out.to_owned(),
    }
}

/// A square with the first letters of the name.
fn icon(name: &str) -> String {
    const COLORS: [&str; 15] = [
        "#dc2626", "#ea580c", "#d97706", "#16a34a", "#059669", "#0d9488", "#0891b2", "#0284c7",
        "#2563eb", "#4f46e5", "#7c3aed", "#9333ea", "#c026d3", "#db2777", "#e11d48",
    ];
    let words = name.split(|letter: char| !letter.is_alphanumeric());
    let letters: String = words
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    let letters = if letters.is_empty() {
        "?".into()
    } else {
        letters
    };
    let hash = name.chars().fold(0u32, |hash, letter| {
        hash.wrapping_mul(31).wrapping_add(letter as u32)
    });
    let color = COLORS[hash as usize % COLORS.len()];
    let size = if letters.chars().count() > 1 { 26 } else { 32 };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\">\n  <rect width=\"64\" height=\"64\" rx=\"14\" fill=\"{color}\"/>\n  <text x=\"32\" y=\"32\" dy=\"0.35em\" text-anchor=\"middle\" font-family=\"ui-sans-serif, system-ui, -apple-system, sans-serif\" font-size=\"{size}\" font-weight=\"600\" fill=\"#ffffff\">{letters}</text>\n</svg>\n"
    )
}

/// A folder of its own for a new project, which nothing else has.
async fn claim(root: &Path, name: &str) -> Result<PathBuf, String> {
    let problem =
        |error: std::io::Error| format!("The folder for the project could not be made: {error}");
    tokio::fs::create_dir_all(root).await.map_err(problem)?;
    let name = folder_name(name);
    for number in 1..=MOST_NAMES {
        let folder = match number {
            1 => root.join(&name),
            _ => root.join(format!("{name}-{number}")),
        };
        match tokio::fs::create_dir(&folder).await {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(problem(error)),
        }
    }
    Err(format!("Every folder name for \"{name}\" is taken."))
}

/// Makes the folder a repository with a first commit. Gives why there is no commit, if there is none.
async fn fill(folder: &Path, name: &str) -> Result<Option<String>, Failure> {
    let git = |args: &[&str]| {
        let mut command = files::git(folder);
        command.args(args);
        files::ask(command, None)
    };
    let usual = git(&["config", "--get", "init.defaultBranch"])
        .await?
        .text();
    let branch = Some(usual.trim())
        .filter(|name| !name.is_empty())
        .unwrap_or("main");
    let made = git(&["init", &format!("--initial-branch={branch}")]).await?;
    if made.code != Some(0) {
        return Err(made.error_text().into());
    }
    let readme = format!(
        "<img src=\"assets/icon.svg\" width=\"64\" height=\"64\" alt=\"\">\n\n# {name}\n\nCreated in Slop Factory.\n"
    );
    tokio::fs::write(folder.join("README.md"), readme).await?;
    tokio::fs::create_dir(folder.join("assets")).await?;
    tokio::fs::write(folder.join("assets/icon.svg"), icon(name)).await?;
    let add = [
        "-c",
        "core.safecrlf=false",
        "add",
        "--force",
        "--",
        "README.md",
        "assets/icon.svg",
    ];
    git(&add).await?;
    let commit = git(&["commit", "--message", "Initial commit"]).await?;
    if commit.code == Some(0) {
        return Ok(None);
    }
    let problem = commit.error_text();
    let nameless = [
        "identity unknown",
        "tell me who you are",
        "name was given",
        "email was given",
    ];
    let lower = problem.to_lowercase();
    Ok(Some(
        if nameless.iter().any(|words| lower.contains(words)) {
            "Git has no name or email on this machine. Set user.name and user.email, then commit."
                .into()
        } else {
            problem.trim().chars().take(500).collect()
        },
    ))
}

async fn create_new(call: Call) -> Outcome {
    let no = |message: &str| {
        let error = json!({ "_tag": "OrchestrationDispatchCommandError", "message": message });
        Ok(Err(failed(error)))
    };
    let name = call.text("name").trim().to_owned();
    if name.is_empty() || name.chars().count() > 200 {
        return no("The project needs a name of at most 200 letters.");
    }
    let folder = match claim(&named_root(&call.app), &name).await {
        Ok(folder) => folder,
        Err(message) => return no(&message),
    };
    // Only this folder was made here, so only it goes when something fails.
    let problem = match fill(&folder, &name).await {
        Ok(problem) => problem,
        Err(error) => {
            let _ = tokio::fs::remove_dir_all(&folder).await;
            return no(&format!("The project could not be made: {error}"));
        }
    };
    let id = time::uuid();
    let input = json!({
        "type": "project.create", "commandId": format!("named-project:{id}"), "projectId": id,
        "title": name, "workspaceRoot": folder.to_string_lossy(),
    });
    match projects::change(&call.app, input).await? {
        Ok(project) => {
            let mut answer = json!({ "projectId": id, "workspaceRoot": project["workspaceRoot"] });
            if let Some(problem) = problem.filter(|problem| !problem.is_empty()) {
                answer["commitError"] = problem.into();
            }
            Ok(Ok(answer.to_string()))
        }
        Err((_, message)) => {
            let _ = tokio::fs::remove_dir_all(&folder).await;
            no(&message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_of_git_is_read() {
        let line = "Receiving objects:  42% (420/1000), 1.20 MiB | 300.00 KiB/s";
        let wanted = (
            "receiving",
            Some(42),
            Some("1.20 MiB | 300.00 KiB/s".to_owned()),
        );
        assert_eq!(progress(line), Some(wanted));
        let done = "remote: Counting objects: 100% (5/5), done.";
        assert_eq!(progress(done), Some(("counting", Some(100), None)));
        assert_eq!(
            progress("remote: Enumerating objects: 5, done."),
            Some(("counting", None, None))
        );
        assert_eq!(progress("fatal: repository not found"), None);
    }

    #[test]
    fn no_password_is_shown() {
        assert_eq!(
            without_password("https://me:key@a.b/c.git"),
            "https://a.b/c.git"
        );
        assert_eq!(
            without_password("git@github.com:a/b.git"),
            "git@github.com:a/b.git"
        );
        assert_eq!(without_password("https://a.b/c@d"), "https://a.b/c@d");
        let line = "fatal: unable to access 'https://me:key@a.b/c.git/': no";
        assert_eq!(
            line_without_passwords(line),
            "fatal: unable to access 'https://a.b/c.git/': no"
        );
    }

    #[test]
    fn names_become_folders() {
        let names = [
            "Tea house",
            "  Crème brûlée! ",
            "ខ្មែរ",
            "con",
            "com1",
            "a--b__c",
        ];
        let folders = [
            "tea-house",
            "creme-brulee",
            "project",
            "con-project",
            "com1-project",
            "a-b-c",
        ];
        assert_eq!(names.map(folder_name), folders);
        assert!(icon("Tea <house>").contains(">TH<"));
    }

    #[tokio::test]
    async fn a_repository_is_cloned_and_a_failure_says_why() {
        let root = std::env::temp_dir().join(time::uuid());
        let source = claim(&root, "source").await.unwrap();
        assert_eq!(claim(&root, "source").await.unwrap(), root.join("source-2"));
        fill(&source, "Source").await.unwrap();
        // Without a name for commits there is nothing in it, which can be cloned too.
        let told = |_: Value| {};
        let copy = root.join("copy");
        clone(&source.to_string_lossy(), &copy, &told)
            .await
            .unwrap();
        assert!(copy.join(".git").is_dir());
        let problem = clone(
            &root.join("nowhere").to_string_lossy(),
            &root.join("no"),
            &told,
        )
        .await;
        assert!(problem.unwrap_err().contains("does not"));
        discard(&copy).await.unwrap();
        assert!(copy.is_dir() && !copy.join(".git").exists());
        std::fs::write(copy.join("mine.txt"), "x").unwrap();
        assert!(discard(&copy).await.is_err() && copy.join("mine.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
