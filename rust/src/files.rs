//! Folders and files of a project, the current branch and this computer's memory. Reading may reach
//! every file this user can read, as in the original, except the server's own. Writing stays in the
//! project.

use crate::db::Failure;
use crate::extra::process::{self, Finished, Limits};
use crate::paths::{self, inside, is_internal, is_network, real};
use crate::registry::Registry;
use crate::rpc::failed;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const MAX_FILE: u64 = 1024 * 1024;
const MAX_COMPARED: u64 = 10 * 1024 * 1024;
const MAX_IGNORED: usize = 200;
const MAX_ANSWER: usize = 16 * 1024 * 1024;
/// Names sent to Git at once.
const PART: usize = 1000;
const BOM: &str = "\u{feff}";

pub fn register(registry: &mut Registry) {
    let read = "filesystem:read";
    registry.method("projects.listEntries", read, |call| async move {
        let (cwd, folder) = (call.text("cwd"), call.payload["directoryPath"].as_str());
        Ok(match folder {
            Some(folder) => list_entries(&cwd, folder).await,
            None => crate::search::all(cwd).await?,
        })
    });
    registry.method("projects.listIgnoredFiles", read, |call| async move {
        Ok(Ok(
            ignored_files(&call.text("cwd"), &call.text("query")).await
        ))
    });
    registry.method("projects.readFile", read, |call| async move {
        let missing_is_fine = call.payload["allowMissing"] == true;
        let (cwd, path) = (call.text("cwd"), call.text("relativePath"));
        let data_dir = call.app.identity.data_dir.clone();
        let work = move || read_file(&data_dir, &cwd, &path, missing_is_fine);
        Ok(tokio::task::spawn_blocking(work).await?)
    });
    registry.method(
        "projects.writeFile",
        "filesystem:write",
        |call| async move {
            let (cwd, path) = (call.text("cwd"), call.text("relativePath"));
            let contents = call.payload["contents"]
                .as_str()
                .ok_or("nothing to write")?
                .to_owned();
            let known = crate::workspaces::knows(&call.app, &cwd).await;
            let revisions: Option<Vec<String>> =
                call.payload["ifRevisions"].as_array().map(|list| {
                    let texts = list
                        .iter()
                        .filter_map(|one| one.as_str().map(str::to_owned));
                    texts.collect()
                });
            let work = move || write_file(known, &cwd, &path, &contents, revisions);
            Ok(tokio::task::spawn_blocking(work).await?)
        },
    );
    registry.method("filesystem.getMetadata", read, |call| async move {
        let data_dir = call.app.identity.data_dir.clone();
        let work = move || {
            let paths = call.payload["paths"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let entries = paths.iter().map(|path| about(&data_dir, path.as_str()?));
            json!({ "entries": entries.collect::<Vec<_>>() }).to_string()
        };
        Ok(Ok(tokio::task::spawn_blocking(work).await?))
    });
    registry.method("filesystem.browse", read, |call| async move {
        let (cwd, partial) = (
            call.payload["cwd"].as_str().map(str::to_owned),
            call.text("partialPath"),
        );
        Ok(tokio::task::spawn_blocking(move || browse(cwd.as_deref(), &partial)).await?)
    });
    registry.method(
        "server.getHostResources",
        "orchestration:read",
        |call| async move {
            let folder = call.app.identity.data_dir.clone();
            let mut found = host_resources().await?;
            let disk = tokio::task::spawn_blocking(move || crate::pressure::disk(&folder));
            let (free, total) = disk.await?.unzip();
            found["diskFreeBytes"] = json!(free);
            found["diskTotalBytes"] = json!(total);
            Ok(Ok(found.to_string()))
        },
    );
}

/// Variables that would point Git at another repository, as a hook sets them.
const SELECTORS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];
const GIT_TIME: Duration = Duration::from_secs(30);

/// Lets Git find the repository from its folder alone, whatever this server was started in.
pub fn own_repository(command: &mut Command) {
    for name in SELECTORS {
        command.env_remove(name);
    }
}

/// Git without a console window, a pager, or a prompt that nobody would see.
pub fn git(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    own_repository(&mut command);
    process::own_group(&mut command);
    command
        .current_dir(cwd)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        // A project's own settings must not start a program just because its files are read.
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    command
}

/// Runs Git to its end, but not for ever: a folder can be on a drive that no longer answers.
pub async fn ask(command: Command, input: Option<&[u8]>) -> Result<Finished, Failure> {
    let limits = Limits {
        time: GIT_TIME,
        bytes: MAX_ANSWER,
    };
    let finished = process::run(command, input, limits).await?;
    finished.ok_or_else(|| "Git took too long".into())
}

pub async fn branch(cwd: &str) -> Value {
    let mut command = git(Path::new(cwd));
    command.args(["symbolic-ref", "--short", "-q", "HEAD"]);
    let output = ask(command, None).await;
    let name = output
        .as_ref()
        .map(|output| output.text().trim().to_owned())
        .unwrap_or_default();
    // Exit code 1 is a commit without a branch; 128 is a folder without Git.
    let is_repo = output.is_ok_and(|output| output.code != Some(128));
    json!({ "refName": if name.is_empty() { None } else { Some(name) }, "isRepo": is_repo })
}

pub async fn host_resources() -> Result<Value, Failure> {
    let (total, available, cpus, used) = tokio::task::spawn_blocking(|| {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        system.refresh_cpu_usage();
        // Use is the change between two readings.
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(200)));
        system.refresh_cpu_usage();
        let cpus = system.cpus().len();
        (
            system.total_memory(),
            system.available_memory(),
            cpus,
            system.global_cpu_usage(),
        )
    })
    .await?;
    let sampled_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as u64;
    Ok(json!({
        "sampledAt": sampled_at,
        "cpuUtilization": f64::from(used) / 100.0,
        "cpuCount": cpus,
        "availableMemoryBytes": available,
        "totalMemoryBytes": total,
    }))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn is_git_name(name: &str) -> bool {
    // Windows drops dots and spaces at the end, knows short names, and has no upper case. macOS
    // drops some characters that nobody sees.
    let name: String = name
        .chars()
        .filter(|sign| !matches!(sign, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'))
        .collect();
    let name = name.split(':').next().unwrap_or_default();
    let name = name.trim_end_matches(['.', ' ']).to_lowercase();
    name == ".git" || name == "git~1"
}

fn in_git(path: &Path) -> bool {
    path.iter().any(|part| is_git_name(&part.to_string_lossy()))
}

/// What a client may list: the project, and what a link in it leads to, but not another computer.
fn listable(path: &Path) -> bool {
    !is_network(&text(path)) && !in_git(path)
}

struct Entry {
    path: String,
    is_folder: bool,
}

fn read_folder(cwd: &str, relative: &str) -> Option<(PathBuf, Vec<Entry>, bool)> {
    let root = paths::tidy(&paths::from_client(cwd));
    let named = if relative.is_empty() {
        root.clone()
    } else {
        paths::below(&root, relative)?
    };
    let prefix = text(named.strip_prefix(&root).ok()?).replace('\\', "/");
    let (real_root, folder) = (real(&root)?, real(&named)?);
    let own_share = is_network(&text(&real_root)) && folder.starts_with(&real_root);
    if in_git(Path::new(&prefix)) || !(listable(&folder) || (own_share && !in_git(&folder))) {
        return None;
    }
    // A folder above this one would open again and again when everything is unfolded.
    let above: Vec<PathBuf> = std::iter::once(real_root.clone())
        .chain(
            named
                .ancestors()
                .take_while(|path| *path != root)
                .filter_map(real),
        )
        .collect();
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&folder).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let is_folder = if kind.is_symlink() {
            let Some(target) = real(&entry.path()).filter(|path| listable(path)) else {
                continue;
            };
            match std::fs::metadata(&target) {
                Ok(info) if info.is_file() => false,
                Ok(info)
                    if info.is_dir() && !above.iter().any(|path| path.starts_with(&target)) =>
                {
                    true
                }
                _ => continue,
            }
        } else if kind.is_dir() || kind.is_file() {
            kind.is_dir()
        } else {
            continue;
        };
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        entries.push(Entry { path, is_folder });
    }
    entries.sort_by(|one, other| one.path.cmp(&other.path));
    let linked = folder != real_root.join(&prefix);
    Some((folder, entries, linked))
}

/// Runs Git with names on its input and gives back the names it answers.
async fn ask_git(folder: &Path, args: &[&str], names: &[&str]) -> Option<(i32, HashSet<String>)> {
    let mut command = git(folder);
    command.args(args);
    let input: String = names.iter().map(|name| format!("./{name}\0")).collect();
    let output = ask(command, Some(input.as_bytes())).await.ok()?;
    let answer = output.text();
    let names = answer
        .split('\0')
        .map(|name| name.trim_start_matches("./").to_owned());
    Some((output.code?, names.collect()))
}

/// Which of a folder's names Git ignores. Without Git, none. Asked in the folder itself, so that a
/// repository inside the project answers for its own files.
async fn ignored(folder: &Path, names: &[&str]) -> HashSet<String> {
    let mut found = HashSet::new();
    for part in names.chunks(PART) {
        // A name such as `[id]` is not a pattern here.
        let args = ["check-ignore", "-z", "--stdin"];
        match ask_git(folder, &args, part).await {
            Some((0 | 1, names)) => found.extend(names),
            _ => break,
        }
    }
    found
}

pub async fn list_entries(cwd: &str, relative: &str) -> Result<String, Value> {
    let (root, folder) = (cwd.to_owned(), relative.to_owned());
    let read = tokio::task::spawn_blocking(move || read_folder(&root, &folder)).await;
    let Some((folder, entries, _)) = read.ok().flatten() else {
        let root = text(&paths::tidy(&paths::from_client(cwd)));
        let asked = text(&paths::tidy(&Path::new(&root).join(relative)));
        return Err(failed(json!({
            "_tag": "ProjectListEntriesError", "cwd": cwd, "normalizedCwd": root,
            "failure": if Path::new(&root).is_dir() { "directory_list_failed" } else { "workspace_root_not_found" },
            "detail": format!("Failed to read workspace directory '{asked}' while browsing '{relative}' from '{root}'."),
            "message": format!("Failed to list workspace entries in '{cwd}'."),
        })));
    };
    let names: Vec<&str> = entries
        .iter()
        .map(|entry| entry.path.rsplit('/').next().unwrap_or(&entry.path))
        .collect();
    let ignored = ignored(&folder, &names).await;
    let list: Vec<_> = entries
        .iter()
        .zip(&names)
        .map(|(entry, name)| {
            let mut shown = json!({
                "path": entry.path,
                "kind": if entry.is_folder { "directory" } else { "file" },
            });
            if ignored.contains(*name) {
                shown["ignored"] = true.into();
            }
            shown
        })
        .collect();
    Ok(json!({ "entries": list, "truncated": false }).to_string())
}

/// Files that Git ignores, for copying to a new worktree. Folders such as `node_modules` are left
/// out as a whole.
async fn ignored_files(cwd: &str, query: &str) -> String {
    let root = paths::from_client(cwd);
    let args = [
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "--no-empty-directory",
        "-z",
    ];
    let mut command = git(&root);
    command.args(args);
    let output = ask(command, None).await;
    let query = query.trim().to_lowercase();
    let mut names: Vec<String> = output
        .ok()
        .filter(|output| output.code == Some(0))
        .map(|output| {
            let list = output.text();
            let wanted = |name: &&str| {
                !name.is_empty() && !name.ends_with('/') && name.to_lowercase().contains(&query)
            };
            list.split('\0').filter(wanted).map(str::to_owned).collect()
        })
        .unwrap_or_default();
    names.sort();
    let truncated = names.len() > MAX_IGNORED;
    names.truncate(MAX_IGNORED);
    let files: Vec<_> = names
        .iter()
        .filter_map(|name| {
            let info = std::fs::symlink_metadata(root.join(name)).ok()?;
            info.is_file()
                .then(|| json!({ "path": name, "byteLength": info.len() }))
        })
        .collect();
    json!({ "files": files, "truncated": truncated }).to_string()
}

/// Why a file was not read or written.
#[derive(Debug, PartialEq)]
enum Refusal {
    /// The name leads out of the project, or to the server's own files.
    Outside,
    /// A link leads out of the project.
    LinkOutside(PathBuf),
    NotFile(PathBuf),
    Binary(PathBuf),
    Changed(PathBuf),
    Failed(&'static str, PathBuf),
}

fn refused(reading: bool, cwd: &str, relative: &str, refusal: Refusal) -> Value {
    let verb = if reading { "read" } else { "write" };
    let mut error = json!({
        "_tag": if reading { "ProjectReadFileError" } else { "ProjectWriteFileError" },
        "cwd": cwd, "relativePath": relative,
        "message": format!("Failed to {verb} workspace file '{relative}' in '{cwd}'."),
    });
    let (failure, path) = match refusal {
        Refusal::Outside => ("workspace_path_outside_root", None),
        Refusal::LinkOutside(path) => {
            error["resolvedWorkspaceRoot"] = real(&paths::from_client(cwd))
                .map(|root| text(&root))
                .into();
            ("resolved_path_outside_root", Some(path))
        }
        Refusal::NotFile(path) => ("path_not_file", Some(path)),
        Refusal::Binary(path) => ("binary_file", Some(path)),
        Refusal::Changed(path) => ("changed_on_disk", Some(path)),
        Refusal::Failed(operation, path) => {
            error["operation"] = operation.into();
            error["operationPath"] = text(&path).into();
            ("operation_failed", Some(path))
        }
    };
    error["failure"] = failure.into();
    if let Some(path) = path {
        error["resolvedPath"] = text(&path).into();
    }
    failed(error)
}

struct Found {
    /// Nothing while the file does not exist, which can be fine.
    path: Option<PathBuf>,
    outside: bool,
}

fn missing(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound
}

/// The real place of a path whose last parts may not exist yet. A link that leads nowhere is not a
/// missing file: following it could make one elsewhere.
fn real_place(path: &Path) -> std::io::Result<(PathBuf, bool)> {
    let mut rest = PathBuf::new();
    let mut known = path;
    loop {
        match known.canonicalize() {
            Ok(found) => {
                let exists = rest.as_os_str().is_empty();
                let found = paths::plain(found);
                return Ok((if exists { found } else { found.join(rest) }, exists));
            }
            Err(error) if missing(&error) && std::fs::symlink_metadata(known).is_err() => {
                let (Some(parent), Some(name)) = (known.parent(), known.file_name()) else {
                    return Err(error);
                };
                let name = Path::new(name);
                rest = if rest.as_os_str().is_empty() {
                    name.into()
                } else {
                    name.join(rest)
                };
                known = parent;
            }
            Err(error) => return Err(error),
        }
    }
}

fn find_to_read(cwd: &str, relative: &str, missing_is_fine: bool) -> Result<Found, Refusal> {
    let root = paths::tidy(&paths::from_client(cwd));
    let asked = paths::from_client(relative);
    let place = |path: &Path| match real_place(path) {
        Ok((found, true)) => Ok(Some(found)),
        Ok((found, false)) if missing_is_fine => Ok((!found.exists()).then_some(found)),
        _ => Err(Refusal::Failed("realpath-target", path.to_owned())),
    };
    if is_network(relative) && !paths::tidy(&asked).starts_with(&root) {
        return Err(Refusal::Outside);
    }
    if asked.is_absolute() {
        let asked = if is_network(relative) {
            paths::tidy(&asked)
        } else {
            asked
        };
        let path = place(&asked)?.filter(|path| path.exists());
        return Ok(Found {
            path,
            outside: false,
        });
    }
    let named = paths::below(&root, relative).ok_or(Refusal::Outside)?;
    let path = place(&named)?;
    let real_root = real(&root).unwrap_or_else(|| root.clone());
    let outside = path
        .as_ref()
        .is_some_and(|path| !path.starts_with(&real_root));
    match path {
        Some(path) if outside && is_network(&text(&path)) => Err(Refusal::LinkOutside(path)),
        path => Ok(Found {
            path: path.filter(|path| path.exists()),
            outside,
        }),
    }
}

/// The start of a file, if it is text, and its whole size.
fn read_text(path: &Path, most: u64) -> Result<(String, u64), Refusal> {
    let failed = |operation| move |_| Refusal::Failed(operation, path.to_owned());
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    // A pipe that nobody writes to would wait for ever.
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, nix::libc::O_NONBLOCK);
    if path.is_dir() {
        return Err(Refusal::NotFile(path.to_owned()));
    }
    let file = options.open(path).map_err(failed("open"))?;
    let info = file.metadata().map_err(failed("stat"))?;
    if !info.is_file() {
        return Err(Refusal::NotFile(path.to_owned()));
    }
    let mut bytes = Vec::new();
    file.take(most)
        .read_to_end(&mut bytes)
        .map_err(failed("read"))?;
    let size = info.len().max(bytes.len() as u64);
    let binary = || Refusal::Binary(path.to_owned());
    if bytes.contains(&0) {
        return Err(binary());
    }
    let whole = match std::str::from_utf8(&bytes) {
        Ok(_) => bytes.len(),
        // The limit can cut a character in two.
        Err(error) if size > most && error.error_len().is_none() => error.valid_up_to(),
        Err(_) => return Err(binary()),
    };
    bytes.truncate(whole);
    let text = String::from_utf8(bytes).map_err(|_| binary())?;
    Ok((
        text.strip_prefix(BOM).map(str::to_owned).unwrap_or(text),
        size,
    ))
}

pub fn read_file(
    data_dir: &Path,
    cwd: &str,
    relative: &str,
    missing_is_fine: bool,
) -> Result<String, Value> {
    let read = || {
        let found = find_to_read(cwd, relative, missing_is_fine)?;
        let Some(path) = found.path else {
            return Ok(json!({
                "relativePath": relative, "contents": "", "byteLength": 0,
                "truncated": false, "exists": false,
            }));
        };
        if is_internal(data_dir, &path) {
            return Err(Refusal::Outside);
        }
        let (contents, size) = read_text(&path, MAX_FILE)?;
        let mut answer = json!({
            "relativePath": relative, "contents": contents, "byteLength": size,
            "truncated": size > MAX_FILE,
        });
        if found.outside {
            answer["readOnly"] = true.into();
        }
        Ok(answer)
    };
    read()
        .map(|answer| answer.to_string())
        .map_err(|refusal| refused(true, cwd, relative, refusal))
}

/// Whether a path is in a folder that Git keeps its own files in, also one without the usual name.
/// Settings and hooks there can start programs.
fn in_git_folder(path: &Path) -> bool {
    if in_git(path) {
        return true;
    }
    for folder in path.ancestors().skip(1) {
        let has = |name: &str| std::fs::symlink_metadata(folder.join(name));
        if has("HEAD").is_ok()
            && (has("commondir").is_ok() || (has("objects").is_ok() && has("refs").is_ok()))
        {
            return true;
        }
        if has(".git").is_ok_and(|info| info.is_file()) {
            return false;
        }
    }
    false
}

/// The same as `fileContentRevision` in the app: the length and a hash of the text.
fn revision(text: &str) -> String {
    let hash = crate::assets::hex(&Sha256::digest(text));
    format!("{}:{hash}", text.encode_utf16().count())
}

/// One save at a time, so that two made from the same text do not both replace it.
static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn write_file(
    known: bool,
    cwd: &str,
    relative: &str,
    contents: &str,
    revisions: Option<Vec<String>>,
) -> Result<String, Value> {
    let write = || {
        let root = paths::tidy(&paths::from_client(cwd));
        let named = paths::below(&root, relative)
            .filter(|_| known)
            .ok_or(Refusal::Outside)?;
        let real_root =
            real(&root).ok_or(Refusal::Failed("realpath-workspace-root", root.clone()))?;
        let _turn = SAVING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let failed = |operation, path: &Path| Refusal::Failed(operation, path.to_owned());
        let (path, exists) = real_place(&named).map_err(|_| failed("realpath-target", &named))?;
        let own_name = real_root.join(named.strip_prefix(&root).unwrap_or(&named));
        if path == real_root
            || !path.starts_with(&real_root)
            || in_git_folder(&path)
            || in_git_folder(&own_name)
        {
            return Err(Refusal::LinkOutside(path));
        }
        if let Some(revisions) = revisions {
            let own = revision(contents);
            let same = match read_text(&path, MAX_COMPARED) {
                Ok((text, size)) => {
                    let now = revision(&text);
                    size <= MAX_COMPARED && (now == own || revisions.contains(&now))
                }
                Err(Refusal::Binary(_) | Refusal::Failed("open", _)) => false,
                Err(refusal) => return Err(refusal),
            };
            if !same {
                return Err(Refusal::Changed(path));
            }
        }
        // Reading leaves this mark out, so saving must not lose it.
        let mut start = [0; 3];
        let marked = exists
            && !contents.starts_with(BOM)
            && std::fs::File::open(&path)
                .and_then(|mut file| file.read_exact(&mut start))
                .is_ok()
            && start == *BOM.as_bytes();
        let contents = if marked {
            format!("{BOM}{contents}")
        } else {
            contents.to_owned()
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|_| failed("make-directory", folder))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        // A link that was put there after the check is not followed.
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, nix::libc::O_NOFOLLOW);
        let written = options
            .open(&path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, contents.as_bytes()));
        written.map_err(|_| failed("write-file", &path))
    };
    write()
        .map(|()| json!({ "relativePath": relative }).to_string())
        .map_err(|refusal| refused(false, cwd, relative, refusal))
}

/// What a path that an agent wrote stands for. A path on another computer is not looked at.
fn about(data_dir: &Path, asked: &str) -> Option<Value> {
    let path = paths::from_client(asked);
    if !path.is_absolute() || is_network(asked) {
        return None;
    }
    let path = real(&path).filter(|path| !is_internal(data_dir, path))?;
    let info = std::fs::metadata(&path).ok()?;
    if info.is_dir() {
        return Some(json!({ "kind": "directory" }));
    }
    if !info.is_file() {
        return Some(json!({ "kind": "other" }));
    }
    let mut about = json!({ "kind": "file", "byteLength": info.len() });
    if path.extension().is_none() {
        let mut start = Vec::new();
        let _ = std::fs::File::open(&path)
            .ok()?
            .take(512)
            .read_to_end(&mut start);
        if let Some(kind) = crate::media::type_of_start(&start) {
            about["mimeType"] = kind.into();
        }
    }
    Some(about)
}

/// The folders that a half-typed path can go on with.
fn browse(cwd: Option<&str>, partial: &str) -> Result<String, Value> {
    let relative = matches!(partial, "." | "..")
        || ["./", "../", ".\\", "..\\"]
            .iter()
            .any(|start| partial.starts_with(start));
    let windows_path = is_network(partial) || partial.as_bytes().get(1) == Some(&b':');
    let error = |failure: &str, message: String| {
        Err(failed(json!({
            "_tag": "FilesystemBrowseError", "cwd": cwd, "partialPath": partial,
            "failure": failure, "message": message,
        })))
    };
    if !cfg!(windows) && windows_path {
        let message = "Windows paths can only be browsed on Windows.".to_owned();
        return error("windows_path_unsupported", message);
    }
    let path = if relative {
        let Some(cwd) = cwd else {
            let message = "Choose a project before browsing a relative path.".to_owned();
            return error("current_project_required", message);
        };
        paths::from_client(cwd).join(partial)
    } else {
        let path = paths::from_client(partial);
        std::path::absolute(&path).unwrap_or(path)
    };
    let path = paths::tidy(&path);
    let whole = partial.ends_with(['/', '\\']) || partial == "~";
    let (parent, start) = match (whole, path.parent(), path.file_name()) {
        (false, Some(parent), Some(name)) => {
            (parent.to_owned(), name.to_string_lossy().to_lowercase())
        }
        _ => (path, String::new()),
    };
    let list = match std::fs::read_dir(&parent) {
        Ok(list) => list.flatten().collect(),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Vec::new(),
        Err(_) => {
            let message = format!("Failed to read directory '{}'.", text(&parent));
            return error("read_directory_failed", message);
        }
    };
    let mut names: Vec<String> = list
        .iter()
        .filter(|entry| {
            let kind = entry.file_type();
            kind.is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            let shown = whole || start.starts_with('.') || !name.starts_with('.');
            shown && name.to_lowercase().starts_with(&start) && name.trim_end() == name
        })
        .collect();
    names.sort_by_key(|name| natural(name));
    let entries: Vec<_> = names
        .iter()
        .map(|name| json!({ "name": name, "fullPath": text(&parent.join(name)) }))
        .collect();
    Ok(json!({ "parentPath": text(&parent), "entries": entries }).to_string())
}

/// Orders `a2` before `a10`.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut parts = Vec::new();
    let mut rest = name.to_lowercase();
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number = rest[..digits].parse().unwrap_or(u64::MAX);
        let end = rest[digits..]
            .find(|sign: char| sign.is_ascii_digit())
            .map_or(rest.len(), |at| at + digits);
        let word = rest[digits..end].to_owned();
        parts.push((if digits == 0 { u64::MAX } else { number }, word));
        rest = rest.split_off(end);
    }
    parts
}

/// A path inside the project that is not one of the server's own files.
pub fn readable(data_dir: &Path, root: &Path, relative: &str) -> Option<PathBuf> {
    inside(root, relative).filter(|path| !is_internal(data_dir, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_works_in_its_folder_and_not_where_the_server_was_started() {
        let index = std::ffi::OsStr::new("GIT_INDEX_FILE");
        let mut command = git(Path::new("/"));
        let of = |command: &Command, name| {
            let mut all = command.as_std().get_envs();
            let found = all.find(|(known, _)| *known == name);
            found.map(|(_, value)| value.map(|value| value.to_owned()))
        };
        for name in SELECTORS {
            assert_eq!(of(&command, name.as_ref()), Some(None), "{name}");
        }
        // One that a command needs itself still counts.
        command.env(index, "own");
        assert_eq!(of(&command, index), Some(Some("own".into())));
    }

    struct Lab(PathBuf);

    impl Lab {
        fn new() -> Self {
            let base = std::env::temp_dir().join(crate::time::uuid());
            for folder in [
                "project/sub",
                "project/.git",
                "data/secrets",
                "bare/objects",
                "bare/refs",
            ] {
                std::fs::create_dir_all(base.join(folder)).unwrap();
            }
            for (file, text) in [
                ("project/a.txt", "a"),
                ("project/bom.txt", "\u{feff}x\r\n"),
                ("project/.git/config", "c"),
                ("data/secrets/key", "k"),
                ("data/statev2.sqlite", "d"),
                ("out.txt", "o"),
                ("bare/HEAD", "ref: x"),
            ] {
                std::fs::write(base.join(file), text).unwrap();
            }
            std::fs::write(base.join("project/binary"), [b'a', 0xff]).unwrap();
            Lab(real(&base).unwrap())
        }

        fn at(&self, path: &str) -> String {
            text(&self.0.join(path))
        }

        fn read(&self, path: &str) -> Result<Value, String> {
            let answer = read_file(&self.0.join("data"), &self.at("project"), path, false);
            answer
                .map(|text| serde_json::from_str(&text).unwrap())
                .map_err(|error| error["error"]["failure"].as_str().unwrap().to_owned())
        }

        fn write(&self, root: &str, path: &str, revisions: Option<&str>) -> Result<(), String> {
            let revisions = revisions.map(|one| vec![one.to_owned()]);
            write_file(true, &self.at(root), path, "new", revisions)
                .map(|_| ())
                .map_err(|error| error["error"]["failure"].as_str().unwrap().to_owned())
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_text_and_never_the_servers_own_files() {
        let lab = Lab::new();
        assert_eq!(lab.read("a.txt").unwrap()["contents"], "a");
        assert_eq!(lab.read("bom.txt").unwrap()["contents"], "x\r\n");
        assert_eq!(lab.read(&lab.at("out.txt")).unwrap()["contents"], "o");
        for (path, failure) in [
            ("../out.txt", "workspace_path_outside_root"),
            ("sub/../../out.txt", "workspace_path_outside_root"),
            ("//pc/share/x", "workspace_path_outside_root"),
            ("binary", "binary_file"),
            ("sub", "path_not_file"),
            ("gone", "operation_failed"),
        ] {
            assert_eq!(lab.read(path), Err(failure.into()), "{path}");
        }
        for path in [
            "data/secrets/key",
            "data/statev2.sqlite",
            "project/../data/secrets/key",
        ] {
            let refused = lab.read(&lab.at(path));
            assert_eq!(refused, Err("workspace_path_outside_root".into()), "{path}");
        }
    }

    #[test]
    fn writes_only_in_the_project_and_not_for_git() {
        let lab = Lab::new();
        assert_eq!(lab.write("project", "new/folder/x.txt", None), Ok(()));
        assert_eq!(lab.write("project", "bom.txt", None), Ok(()));
        assert_eq!(
            std::fs::read_to_string(lab.at("project/bom.txt")).unwrap(),
            "\u{feff}new"
        );
        for path in [
            ".git/config",
            ".GIT/x",
            ".git./x",
            ".git /x",
            "GIT~1/x",
            ".git::$INDEX_ALLOCATION/x",
            ".g\u{200c}it/x",
            "sub/.git/hooks/pre-commit",
        ] {
            let refused = lab.write("project", path, None);
            assert_eq!(refused, Err("resolved_path_outside_root".into()), "{path}");
        }
        assert!(lab.write("bare", "hooks/pre-push", None).is_err());
        assert!(lab.write("project", "../out.txt", None).is_err());
        assert!(lab.write("project", &lab.at("out.txt"), None).is_err());
        assert!(lab.write("project", "sub", None).is_err());
        assert_eq!(std::fs::read_to_string(lab.at("out.txt")).unwrap(), "o");
        assert_eq!(
            std::fs::read_to_string(lab.at("project/.git/config")).unwrap(),
            "c"
        );
        let unknown = write_file(false, &lab.at("project"), "b.txt", "x", None);
        assert!(unknown.is_err() && !lab.0.join("project/b.txt").exists());
    }

    #[test]
    fn a_save_does_not_replace_what_someone_else_wrote() {
        let lab = Lab::new();
        let changed = Err("changed_on_disk".to_owned());
        assert_eq!(lab.write("project", "a.txt", Some("1:other")), changed);
        assert_eq!(
            lab.write("project", "gone.txt", Some(&revision("a"))),
            changed
        );
        assert_eq!(lab.write("project", "a.txt", Some(&revision("a"))), Ok(()));
        // The same text again is fine, also when the first answer was lost.
        assert_eq!(lab.write("project", "a.txt", Some(&revision("a"))), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn links_can_be_read_but_not_written_through() {
        let lab = Lab::new();
        let link = |to: &str, name: &str| {
            std::os::unix::fs::symlink(lab.0.join(to), lab.0.join("project").join(name)).unwrap();
        };
        link("out.txt", "leads-out");
        link("gone.txt", "leads-nowhere");
        link("data/secrets", "keys");
        link("project", "sub/loop");
        link("project/.git", "g");
        let out = lab.read("leads-out").unwrap();
        assert_eq!(
            (&out["contents"], &out["readOnly"]),
            (&json!("o"), &json!(true))
        );
        assert!(lab.read("keys/key").is_err());
        for path in [
            "leads-out",
            "leads-nowhere",
            "keys/key",
            "keys/new",
            "g/config",
        ] {
            assert!(lab.write("project", path, None).is_err(), "{path}");
        }
        assert!(!lab.0.join("gone.txt").exists());
        assert_eq!(
            std::fs::read_to_string(lab.at("data/secrets/key")).unwrap(),
            "k"
        );
        // A link to a folder above would unfold for ever.
        let list = read_folder(&lab.at("project"), "sub").unwrap().1;
        assert!(list.is_empty());
        assert!(read_folder(&lab.at("project"), "g").is_none());
    }

    #[test]
    fn browses_folders_in_the_order_people_expect() {
        let lab = Lab::new();
        for name in ["n10", "n2", ".hidden"] {
            std::fs::create_dir(lab.0.join("project/sub").join(name)).unwrap();
        }
        let names = |partial: &str| {
            let answer = browse(None, &lab.at(partial)).unwrap();
            let answer: Value = serde_json::from_str(&answer).unwrap();
            let names = answer["entries"].as_array().unwrap().iter();
            names
                .map(|entry| entry["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("project/sub/N"), ["n2", "n10"]);
        assert_eq!(names("project/sub/"), [".hidden", "n2", "n10"]);
        assert!(browse(None, "./x").is_err());
        assert!(cfg!(windows) || browse(None, "C:\\x").is_err());
    }
}
