//! Starts the agents' programs. A program ends together with everything it started: as a process
//! group on Linux and macOS, as a job object on Windows.

use crate::db::Failure;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

/// A line longer than this is not a message; it would only fill the memory.
const MAX_LINE: u64 = 64 * 1024 * 1024;
const MAX_ERROR_TEXT: usize = 4096;

pub enum Said {
    Line(String),
    /// The program ended, with its exit code when it had one.
    Ended(Option<i32>),
}

/// A running program that speaks one JSON message per line.
pub struct Program {
    pub said: mpsc::Receiver<Said>,
    input: Option<mpsc::Sender<String>>,
    child: Arc<tokio::sync::Mutex<Box<dyn ChildWrapper>>>,
    /// The end of what it wrote to its error output, for a failure message.
    pub errors: Arc<Mutex<String>>,
}

/// Finds a program the way a shell does. On Windows a name can stand for `claude.exe` or for the
/// `claude.cmd` that npm makes, and only the full path starts both.
pub fn find(name: &str, path: Option<&str>) -> Option<PathBuf> {
    let endings: Vec<String> = if cfg!(windows) {
        let known = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
        let mut endings: Vec<_> = known.split(';').map(str::to_ascii_lowercase).collect();
        // A name that already has its ending is tried first.
        endings.insert(0, String::new());
        endings
    } else {
        vec![String::new()]
    };
    let usable = |base: &Path| {
        endings.iter().find_map(|ending| {
            let mut file = base.as_os_str().to_owned();
            file.push(ending);
            let file = PathBuf::from(file);
            // npm also leaves a shell script without an ending, which Windows cannot start.
            let runs = !cfg!(windows) || file.extension().is_some();
            (runs && file.is_file()).then_some(file)
        })
    };
    let name = expand(name);
    if name.components().count() > 1 {
        return usable(&name);
    }
    let own = std::env::var("PATH").unwrap_or_default();
    let separator = if cfg!(windows) { ';' } else { ':' };
    let mut folders: Vec<PathBuf> = path
        .unwrap_or(&own)
        .split(separator)
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .collect();
    // Where the makers' own installers put them, after everything the person chose.
    if let Some(home) = std::env::home_dir() {
        folders.push(home.join(".local/bin"));
        folders.push(home.join(".claude/local"));
        if cfg!(windows)
            && let Ok(roaming) = std::env::var("APPDATA")
        {
            folders.push(Path::new(&roaming).join("npm"));
        }
    }
    folders
        .iter()
        .find_map(|folder| usable(&folder.join(&name)))
}

/// `~` as a shell reads it.
pub fn expand(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    }
}

/// The path as other programs expect it: without the `\\?\` that Windows puts before it.
pub fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.to_owned(),
        _ => text.into_owned(),
    }
}

pub fn command(
    program: &Path,
    arguments: &[String],
    cwd: Option<&Path>,
    environment: &HashMap<String, String>,
) -> Command {
    let mut command = Command::new(program);
    command.args(arguments).env_clear().envs(environment);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn wrap(command: Command) -> CommandWrap {
    let mut wrapped = CommandWrap::from(command);
    #[cfg(unix)]
    wrapped.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    {
        // No console window, and a job that ends with this server.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        wrapped.wrap(process_wrap::tokio::CreationFlags(CREATE_NO_WINDOW));
        wrapped.wrap(process_wrap::tokio::JobObject);
    }
    wrapped.wrap(KillOnDrop);
    wrapped
}

impl Program {
    pub fn start(command: Command) -> Result<Self, Failure> {
        let mut child = wrap(command).spawn()?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) = (
            child.stdin().take(),
            child.stdout().take(),
            child.stderr().take(),
        ) else {
            return Err("The program has no input or output.".into());
        };
        let child = Arc::new(tokio::sync::Mutex::new(child));
        let (input, mut lines) = mpsc::channel::<String>(64);
        tokio::spawn(async move {
            while let Some(line) = lines.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err()
                    || stdin.write_all(b"\n").await.is_err()
                    || stdin.flush().await.is_err()
                {
                    break;
                }
            }
        });
        let errors = Arc::new(Mutex::new(String::new()));
        let kept = errors.clone();
        let reading_errors = tokio::spawn(async move {
            let mut buffer = [0; 4096];
            while let Ok(length @ 1..) = stderr.read(&mut buffer).await {
                if let Ok(mut kept) = kept.lock() {
                    kept.push_str(&String::from_utf8_lossy(&buffer[..length]));
                    let mut extra = kept.len().saturating_sub(MAX_ERROR_TEXT);
                    while !kept.is_char_boundary(extra) {
                        extra += 1;
                    }
                    kept.drain(..extra);
                }
            }
        });
        // A few messages wait here at most, so a slow disk slows the program instead of filling
        // the memory.
        let (out, said) = mpsc::channel(64);
        let ending = child.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match (&mut reader)
                    .take(MAX_LINE)
                    .read_until(b'\n', &mut line)
                    .await
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let text = String::from_utf8_lossy(&line).trim().to_owned();
                        if !text.is_empty() && out.send(Said::Line(text)).await.is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(500), reading_errors).await;
            // It closed its output, so it ends now or it never will.
            let mut code = None;
            for _ in 0..100 {
                if let Ok(Some(status)) = ending.lock().await.try_wait() {
                    code = status.code();
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let _ = out.send(Said::Ended(code)).await;
        });
        Ok(Program {
            said,
            input: Some(input),
            child,
            errors,
        })
    }

    pub fn sender(&self) -> Option<mpsc::Sender<String>> {
        self.input.clone()
    }

    pub async fn send(&self, line: String) -> bool {
        match &self.input {
            Some(input) => input.send(line).await.is_ok(),
            None => false,
        }
    }

    /// Asks it to end by closing its input, and ends it with its children after a moment.
    pub async fn stop(mut self) {
        self.input = None;
        for _ in 0..50 {
            // Its output must be read, or it could wait for that and never end.
            while self.said.try_recv().is_ok() {}
            if let Ok(Some(_)) = self.child.lock().await.try_wait() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Also after it ended by itself: what it started may still run.
        let _ = self.child.lock().await.start_kill();
    }
}

/// Runs a program to its end and gives its output, for short questions like `--version`.
pub async fn output(mut command: Command, limit: Duration) -> Option<(bool, String)> {
    command.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = wrap(command).spawn().ok()?;
    let mut stdout = child.stdout().take()?;
    let read = async {
        let mut text = Vec::new();
        let _ = (&mut stdout).take(1 << 20).read_to_end(&mut text).await;
        let status = child.wait().await.ok()?;
        Some((
            status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        ))
    };
    tokio::time::timeout(limit, read).await.ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn ends_a_program_with_what_it_started() {
        let mark = std::env::temp_dir().join(crate::time::uuid());
        let script = format!(
            "sleep 30 & echo $! > {}; echo started; wait",
            mark.display()
        );
        let mut program = Program::start(command(
            Path::new("/bin/sh"),
            &["-c".into(), script],
            None,
            &HashMap::new(),
        ))
        .unwrap();
        assert!(matches!(program.said.recv().await, Some(Said::Line(line)) if line == "started"));
        let child: u32 = std::fs::read_to_string(&mark)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // A process that ended but was not collected yet still has a folder there.
        let runs = || {
            std::fs::read_to_string(format!("/proc/{child}/stat"))
                .is_ok_and(|stat| !stat.contains(") Z "))
        };
        assert!(runs());
        program.stop().await;
        for _ in 0..50 {
            if !runs() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!runs());
        let _ = std::fs::remove_file(mark);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tells_how_a_program_ended() {
        let script = "echo one; echo why >&2; exit 3".to_owned();
        let mut program = Program::start(command(
            Path::new("/bin/sh"),
            &["-c".into(), script],
            None,
            &HashMap::new(),
        ))
        .unwrap();
        assert!(matches!(program.said.recv().await, Some(Said::Line(_))));
        assert!(matches!(
            program.said.recv().await,
            Some(Said::Ended(Some(3)))
        ));
        assert_eq!(program.errors.lock().unwrap().trim(), "why");
    }

    #[test]
    fn finds_programs() {
        assert!(find("cargo-that-is-not-there", None).is_none());
        #[cfg(unix)]
        assert_eq!(
            find("sh", Some("/nowhere:/bin")).unwrap(),
            Path::new("/bin/sh")
        );
        assert_eq!(plain(Path::new(r"\\?\C:\a")), r"C:\a");
    }
}
