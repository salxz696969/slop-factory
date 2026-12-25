//! Finds and starts the programs of agents, talks to them line by line, and ends them together
//! with everything they started: a process group on Linux and macOS, a job on Windows.

use crate::db::Failure;
use process_wrap::tokio::{TokioChildWrapper, TokioCommandWrap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdout, Command};
use tokio::sync::{mpsc, watch};

/// One message can hold a whole picture or file, but not more than this.
const STDERR_KEPT: usize = 4000;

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
    // Where the installers of Claude and Codex put them when PATH does not say so.
    let known = [
        home.join(".local").join("bin"),
        home.join(".bun").join("bin"),
    ];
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

/// A command for a program that `find` found.
pub fn command(program: &Path) -> Command {
    match behind(program) {
        Some((program, first)) => {
            let mut command = Command::new(program);
            command.args(first);
            command
        }
        None => Command::new(program),
    }
}

/// A program that runs. Its messages come out of `lines`; `send` never waits.
pub struct Program {
    input: mpsc::UnboundedSender<String>,
    child: Arc<tokio::sync::Mutex<Box<dyn TokioChildWrapper>>>,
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
        let mut wrapped = TokioCommandWrap::from(command);
        #[cfg(unix)]
        wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
        #[cfg(windows)]
        {
            // Without a console window. The job ends with this server, whatever happens to it.
            const NO_WINDOW: u32 = 0x0800_0000;
            wrapped.wrap(process_wrap::tokio::CreationFlags(
                windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(NO_WINDOW),
            ));
            wrapped.wrap(process_wrap::tokio::JobObject);
        }
        wrapped.wrap(process_wrap::tokio::KillOnDrop);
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

    /// Waits for the end of a program whose output has ended, and gives its exit code.
    pub async fn exit_code(&self) -> Option<i32> {
        let mut ended = self.ended.clone();
        let _ = tokio::time::timeout(Duration::from_secs(1), ended.wait_for(Option::is_some)).await;
        let mut child = self.child.lock().await;
        let waited =
            tokio::time::timeout(Duration::from_secs(2), Box::into_pin(child.wait())).await;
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
        let _ = tokio::time::timeout(Duration::from_secs(5), Box::into_pin(child.wait())).await;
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
