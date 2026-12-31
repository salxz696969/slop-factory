//! Finds and starts the programs of agents, talks to them line by line, and ends them together
//! with everything they started: a process group on Linux and macOS, a job on Windows.

use crate::db::Failure;
use crate::extra::process;
use process_wrap::tokio::ChildWrapper;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdout, Command};
use tokio::sync::{mpsc, watch};

/// One message can hold a whole picture or file, but not more than this.
const STDERR_KEPT: usize = 4000;

static CLI: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

pub fn provide_cli(bin: PathBuf, state: PathBuf) {
    let _ = CLI.set((bin, state));
}

pub fn has_cli() -> bool {
    CLI.get().is_some()
}

/// Where a program is, as the shell would find it. Windows also has `claude.exe` and `claude.cmd`.
pub fn find(name: &str) -> Option<PathBuf> {
    let asked = Path::new(name);
    let endings: Vec<String> = if cfg!(windows) && asked.extension().is_none() {
        vec![".exe".into(), ".cmd".into(), ".bat".into(), ".com".into()]
    } else {
        vec![String::new()]
    };
    let with_endings = |path: PathBuf| {
        endings.iter().find_map(|ending| {
            let mut whole = path.clone().into_os_string();
            whole.push(ending);
            let whole = PathBuf::from(whole);
            whole.is_file().then_some(whole)
        })
    };
    if asked.components().count() > 1 {
        let home = std::env::home_dir();
        let asked = match (asked.strip_prefix("~"), home) {
            (Ok(rest), Some(home)) => home.join(rest),
            _ => asked.to_owned(),
        };
        return with_endings(asked);
    }
    let path = std::env::var_os("PATH")?;
    let home = std::env::home_dir().unwrap_or_default();
    // Where the installers of agents put them. An app that was started before, or not from a terminal, has a PATH
    // that does not say so.
    let own = [
        ".local/bin",
        ".bun/bin",
        ".opencode/bin",
        ".kimi-code/bin",
        ".junie/bin",
        ".npm-global/bin",
        ".volta/bin",
    ];
    let shared = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
    let windows = std::env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join("npm"));
    let known = own.map(|folder| home.join(folder)).into_iter();
    let known = known
        .chain(shared.into_iter().filter(|_| cfg!(unix)))
        .chain(windows.filter(|_| cfg!(windows)));
    std::env::split_paths(&path)
        .chain(known)
        .filter(|folder| folder.is_absolute())
        .find_map(|folder| with_endings(folder.join(name)))
}

/// What a `.cmd` of npm really starts: a program, or a script for Node. Starting that directly
/// keeps the command prompt out of it, which changes quotes and stays behind when it is stopped.
fn behind(shim: &Path) -> Option<(PathBuf, Vec<PathBuf>)> {
    let is_shim = shim
        .extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("cmd"));
    if !is_shim {
        return None;
    }
    let folder = shim.parent()?;
    let text = std::fs::read_to_string(shim).ok()?;
    let target = text
        .split('"')
        .filter_map(|part| {
            part.strip_prefix("%dp0%\\")
                .or_else(|| part.strip_prefix("%~dp0\\"))
        })
        .map(|part| folder.join(part.replace('\\', std::path::MAIN_SEPARATOR_STR)))
        .rfind(|path| path.is_file() && path.file_name().is_some_and(|name| name != "node.exe"))?;
    let ending = target.extension()?.to_str()?.to_ascii_lowercase();
    match ending.as_str() {
        "exe" => Some((target, Vec::new())),
        "js" | "mjs" | "cjs" => {
            let beside = folder.join("node.exe");
            let node = if beside.is_file() {
                beside
            } else {
                find("node")?
            };
            Some((node, vec![target]))
        }
        _ => None,
    }
}

/// A command for a program that `find` found, without a console window.
pub fn command(program: &Path) -> Command {
    let mut command = match behind(program) {
        Some((program, first)) => {
            let mut command = Command::new(program);
            command.args(first);
            command
        }
        None => Command::new(program),
    };
    if let Some((bin, state)) = CLI.get() {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(
            std::iter::once(bin.clone()).chain(std::env::split_paths(&inherited)),
        ) {
            command
                .env("PATH", path)
                .env("SLOP_FACTORY_CLI_STATE_DIR", state);
        }
    }
    process::without_console(&mut command);
    command
}

/// A program that runs. Its messages come out of `lines`; `send` never waits.
pub struct Program {
    input: mpsc::UnboundedSender<String>,
    child: Arc<tokio::sync::Mutex<Box<dyn ChildWrapper>>>,
    ended: watch::Receiver<Option<String>>,
    code: Arc<Mutex<Option<i32>>>,
    stderr: Arc<Mutex<String>>,
}

pub type Output = Lines<BufReader<ChildStdout>>;

impl Program {
    pub fn start(mut command: Command) -> Result<(Self, Output), Failure> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut wrapped = process::together(command);
        let mut child = wrapped.spawn()?;
        let mut stdin = child.stdin().take().ok_or("no input")?;
        let stdout = child.stdout().take().ok_or("no output")?;
        let mut errors = child.stderr().take().ok_or("no error output")?;
        let (input, mut waiting) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(line) = waiting.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
        });
        // Kept in memory only, for the reason of a program that does not start.
        let stderr = Arc::new(Mutex::new(String::new()));
        let kept = stderr.clone();
        let (done, ended) = watch::channel(None);
        tokio::spawn(async move {
            let mut buffer = vec![0; 4096];
            while let Ok(count) = errors.read(&mut buffer).await {
                if count == 0 {
                    break;
                }
                let mut kept = kept.lock().unwrap_or_else(|held| held.into_inner());
                kept.push_str(&String::from_utf8_lossy(&buffer[..count]));
                if kept.len() > STDERR_KEPT {
                    let mut from = kept.len() - STDERR_KEPT;
                    while !kept.is_char_boundary(from) {
                        from += 1;
                    }
                    *kept = kept[from..].to_owned();
                }
            }
            let _ = done.send(Some(String::new()));
        });
        Ok((
            Program {
                input,
                child: Arc::new(tokio::sync::Mutex::new(child)),
                ended,
                code: Arc::default(),
                stderr,
            },
            BufReader::new(stdout).lines(),
        ))
    }

    /// `false` once the program is gone.
    pub fn send(&self, message: &serde_json::Value) -> bool {
        self.input.send(message.to_string()).is_ok()
    }

    /// A line for a program that does not read JSON.
    pub fn write(&self, line: &str) -> bool {
        self.input.send(line.to_owned()).is_ok()
    }

    /// What the program last wrote about its problems. It can name files, so it is only for the
    /// person, and only when the program never got to work.
    pub fn complaint(&self) -> String {
        self.stderr
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .trim()
            .to_owned()
    }

    /// The same once the program has said all: its output can end a moment before its problems arrive.
    pub async fn last_complaint(&self) -> String {
        self.has_said_all().await;
        self.complaint()
    }

    async fn has_said_all(&self) {
        let mut ended = self.ended.clone();
        let _ = tokio::time::timeout(Duration::from_secs(1), ended.wait_for(Option::is_some)).await;
    }

    /// Waits for the end of a program whose output has ended, and gives its exit code.
    pub async fn exit_code(&self) -> Option<i32> {
        self.has_said_all().await;
        let mut child = self.child.lock().await;
        let waited = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        let code = match waited {
            Ok(Ok(status)) => status.code(),
            _ => None,
        };
        let mut known = self.code.lock().unwrap_or_else(|held| held.into_inner());
        if code.is_some() {
            *known = code;
        }
        *known
    }

    /// Ends the program and all it started.
    pub async fn kill(&self) {
        let mut child = self.child.lock().await;
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_behind_the_shims_of_npm() {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        let inside = folder.join("node_modules").join("claude");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("claude.exe"), "").unwrap();
        let shim = folder.join("claude.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\nSETLOCAL\r\n\"%dp0%\\node_modules\\claude\\claude.exe\"   %*\r\n",
        )
        .unwrap();
        let (program, arguments) = behind(&shim).unwrap();
        assert_eq!(program, inside.join("claude.exe"));
        assert!(arguments.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ends_what_a_program_started() {
        let mark = std::env::temp_dir().join(crate::time::uuid());
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            &format!("(sleep 1; touch '{}') & echo ready; wait", mark.display()),
        ]);
        let (program, mut lines) = Program::start(command).unwrap();
        assert_eq!(lines.next_line().await.unwrap().unwrap(), "ready");
        program.kill().await;
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert!(!mark.exists());
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::extra::process::{Limits, run, run_whole};
    use consoles::on_screen;
    use std::os::windows::process::CommandExt;
    use std::time::Instant;

    /// Without a console, as the window of the app is. A program started from there gets a new one.
    const DETACHED: u32 = 0x0000_0008;
    const FOLDER: &str = "SLOP_TEST_FOLDER";

    /// Starts one of the ignored tests below as a program of its own, which has no console.
    fn run_apart(test: &str, folder: &Path) -> bool {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture"])
            .arg(format!("core::program::windows_tests::{test}"))
            .env(FOLDER, folder)
            .creation_flags(DETACHED)
            .stdin(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    fn folder_with(name: &str, script: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), script).unwrap();
        folder
    }

    /// Whether more consoles than before come to the screen within this time.
    async fn one_opens(before: usize, time: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < time {
            if on_screen() > before {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    #[test]
    fn no_console_opens_for_an_agent() {
        // Not a shim of npm, so it is started as it is. It has a child, as `codex.cmd` has.
        let script = "@echo off\r\ncmd /d /c \"echo ready& set /p line=\"\r\n";
        let folder = folder_with("agent.cmd", script);
        assert!(run_apart("starts_agents", &folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[tokio::test]
    #[ignore = "started by the test above"]
    async fn starts_agents() {
        let Some(folder) = std::env::var_os(FOLDER) else {
            return;
        };
        let agent = Path::new(&folder).join("agent.cmd");
        let (before, time) = (on_screen(), Duration::from_secs(2));

        // One that is started without care does open a console, or this test would see nothing.
        let mut plain = std::process::Command::new(&agent)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(one_opens(before, Duration::from_secs(10)).await);
        drop(plain.stdin.take());
        plain.wait().unwrap();
        while on_screen() > before {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let (program, mut lines) = Program::start(command(&agent)).unwrap();
        assert_eq!(lines.next_line().await.unwrap().unwrap(), "ready");
        assert!(!one_opens(before, time).await, "an agent");
        program.kill().await;

        let limits = || Limits { time, bytes: 100 };
        let mut waits = Command::new(&agent);
        waits.kill_on_drop(true);
        let quiet = async { !one_opens(before, time).await };
        // Both wait for input that does not come, until the time is over.
        let (_, quiet) = tokio::join!(run(waits, None, limits()), quiet);
        assert!(quiet, "a program with an end");
        let quiet = async { !one_opens(before, time).await };
        let (_, quiet) = tokio::join!(run_whole(Command::new(&agent), None, limits()), quiet);
        assert!(quiet, "a program in a job");
    }

    #[test]
    fn an_agent_ends_with_the_server() {
        // The child of the agent writes its file after three seconds, if it is still there.
        let script = "@echo off\r\necho ready\r\n\
            cmd /d /c \"ping -n 4 127.0.0.1 >nul& echo late> \"%~dp0mark\"\"\r\n";
        let folder = folder_with("agent.cmd", script);
        assert!(run_apart("ends_at_once", &folder));
        std::thread::sleep(Duration::from_secs(5));
        assert!(!folder.join("mark").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[tokio::test]
    #[ignore = "started by the test above"]
    async fn ends_at_once() {
        let Some(folder) = std::env::var_os(FOLDER) else {
            return;
        };
        let agent = Path::new(&folder).join("agent.cmd");
        let (_program, mut lines) = Program::start(command(&agent)).unwrap();
        assert_eq!(lines.next_line().await.unwrap().unwrap(), "ready");
        tokio::time::sleep(Duration::from_millis(500)).await;
        // Like the end by the Task Manager: nothing of this program is cleaned up.
        std::process::exit(0);
    }
}
