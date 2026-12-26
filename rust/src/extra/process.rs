//! Runs a program to its end, with a time limit and a limit on its output. A program that is
//! given up on, or whose caller went away, is stopped with everything it started.

use crate::db::Failure;
use process_wrap::tokio::{ChildWrapper, CommandWrap};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

pub struct Limits {
    pub time: Duration,
    /// For each of the two outputs. The rest is read and dropped.
    pub bytes: usize,
}

pub struct Finished {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Absent when a signal ended the program.
    pub code: Option<i32>,
    /// Whether either output was longer than the limit.
    pub truncated: bool,
}

impl Finished {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn error_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// Stops a program and its children when dropped, unless it already ended.
pub struct Tree {
    pid: Option<u32>,
}

impl Tree {
    /// The program must have a group of its own, see `own_group`.
    pub fn of(child: &Child) -> Self {
        Tree { pid: child.id() }
    }

    pub fn ended(mut self) {
        self.pid = None;
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let Some(pid) = self.pid else { return };
        #[cfg(unix)]
        {
            use nix::sys::signal::{Signal, killpg};
            let Ok(id) = i32::try_from(pid) else { return };
            let group = nix::unistd::Pid::from_raw(id);
            let _ = killpg(group, Signal::SIGTERM);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                let _ = killpg(group, Signal::SIGKILL);
            });
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(system32("taskkill.exe"))
                .args(["/pid", &pid.to_string(), "/T", "/F"])
                .creation_flags(NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
}

#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

/// A Windows tool by its full path, so that no program of the same name in a project runs.
#[cfg(windows)]
pub fn system32(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&root).join("System32").join(name)
}

/// A command in a process group of its own, without a console window.
pub fn command(program: impl AsRef<std::ffi::OsStr>, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(cwd);
    own_group(&mut command);
    without_console(&mut command);
    command
}

/// This program has no console, so Windows would open one for each command it starts.
pub fn without_console(command: &mut Command) {
    #[cfg(windows)]
    command.creation_flags(NO_WINDOW);
    #[cfg(not(windows))]
    let _ = command;
}

/// A command that ends together with all it starts: a process group, or on Windows a job, which also
/// ends when this program does, however that happens.
pub fn together(command: Command) -> CommandWrap {
    let mut whole = CommandWrap::from(command);
    #[cfg(unix)]
    whole.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    {
        // The job sets the flags of the command anew, and takes over only what stands here.
        let flags = windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(NO_WINDOW);
        whole.wrap(process_wrap::tokio::CreationFlags(flags));
        whole.wrap(process_wrap::tokio::JobObject);
    }
    whole.wrap(process_wrap::tokio::KillOnDrop);
    whole
}

/// Lets `run` stop a command together with what it starts. Windows needs nothing for that.
pub fn own_group(command: &mut Command) {
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    let _ = command;
}

async fn collect(
    stream: Option<impl AsyncRead + Unpin>,
    limit: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::new();
    let Some(mut stream) = stream else {
        return Ok((kept, false));
    };
    let mut buffer = vec![0; 32 * 1024];
    let mut truncated = false;
    loop {
        let count = stream.read(&mut buffer).await?;
        if count == 0 {
            return Ok((kept, truncated));
        }
        let take = count.min(limit - kept.len());
        kept.extend_from_slice(&buffer[..take]);
        truncated |= take < count;
    }
}

async fn finish(
    child: &mut dyn ChildWrapper,
    input: Option<&[u8]>,
    bytes: usize,
) -> Result<Finished, Failure> {
    let stdin = child.stdin().take();
    let write = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            // A program may end without reading all of it, which its exit code already tells.
            let _ = stdin.write_all(input).await;
        }
    };
    let (stdout, stderr) = (child.stdout().take(), child.stderr().take());
    let ((), stdout, stderr) = tokio::join!(write, collect(stdout, bytes), collect(stderr, bytes));
    let ((stdout, first), (stderr, second)) = (stdout?, stderr?);
    let status = child.wait().await?;
    Ok(Finished {
        stdout,
        stderr,
        code: status.code(),
        truncated: first || second,
    })
}

fn with_pipes(command: &mut Command, input: Option<&[u8]>) {
    without_console(command);
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
}

/// `None` when the time ran out.
pub async fn run(
    mut command: Command,
    input: Option<&[u8]>,
    limits: Limits,
) -> Result<Option<Finished>, Failure> {
    with_pipes(&mut command, input);
    let mut child = command.spawn()?;
    let tree = Tree::of(&child);
    let ended = tokio::time::timeout(limits.time, finish(&mut child, input, limits.bytes)).await;
    match ended {
        Ok(finished) => {
            tree.ended();
            finished.map(Some)
        }
        Err(_) => Ok(None),
    }
}

/// Ends all that is left in a job, however its caller goes away.
#[cfg(windows)]
struct Job(Box<dyn ChildWrapper>);

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        let _ = self.0.start_kill();
    }
}

/// Like `run`, for a program that must leave nothing behind, also when it ends by itself or this
/// server is killed. On Windows it runs in a job, which ends with all that is in it.
#[cfg(windows)]
pub async fn run_whole(
    mut command: Command,
    input: Option<&[u8]>,
    limits: Limits,
) -> Result<Option<Finished>, Failure> {
    with_pipes(&mut command, input);
    let mut job = Job(together(command).spawn()?);
    // Only the program itself is waited for, not all that is in the job.
    let work = finish(job.0.inner_mut(), input, limits.bytes);
    match tokio::time::timeout(limits.time, work).await {
        Ok(finished) => finished.map(Some),
        Err(_) => Ok(None),
    }
}

#[cfg(not(windows))]
pub use run as run_whole;

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[tokio::test]
    async fn a_job_leaves_nothing_behind() {
        let mark = std::env::temp_dir().join(format!("slop-job-{}", std::process::id()));
        let helper = std::env::current_exe().unwrap();
        // This test program starts itself: the first starts the second and waits for it, or leaves
        // it alone. That one holds the output open, so both run out of time.
        for step in ["wait", "leave"] {
            let _ = std::fs::remove_file(&mark);
            let mut command = command(&helper, Path::new("."));
            command
                .args([
                    "--ignored",
                    "--exact",
                    "extra::process::windows_tests::helper",
                ])
                .env("SLOP_TEST_MARK", &mark)
                .env("SLOP_TEST_STEP", step);
            let limits = Limits {
                time: Duration::from_millis(1500),
                bytes: 1000,
            };
            assert!(run_whole(command, None, limits).await.unwrap().is_none());
            tokio::time::sleep(Duration::from_secs(5)).await;
            assert!(!mark.exists());
        }
    }

    #[test]
    #[ignore = "started by the test above"]
    #[expect(
        clippy::zombie_processes,
        reason = "what is left behind is what the test above looks at"
    )]
    fn helper() {
        let Ok(mark) = std::env::var("SLOP_TEST_MARK") else {
            return;
        };
        let step = std::env::var("SLOP_TEST_STEP").unwrap_or_default();
        if step == "mark" {
            std::thread::sleep(Duration::from_secs(4));
            std::fs::write(mark, "").unwrap();
            return;
        }
        // Without "wait" it is left on purpose, to see whether it ends too.
        #[expect(clippy::zombie_processes)]
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(std::env::args().skip(1))
            .env("SLOP_TEST_STEP", "mark")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        if step == "wait" {
            child.wait().unwrap();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = command("/bin/sh", Path::new("/"));
        command.args(["-c", script]);
        command
    }

    fn limits(ms: u64) -> Limits {
        Limits {
            time: Duration::from_millis(ms),
            bytes: 10,
        }
    }

    #[tokio::test]
    async fn keeps_the_start_of_a_long_output() {
        let finished = run(
            shell("cat; echo oops >&2; exit 3"),
            Some(b"0123456789abc"),
            limits(5000),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(finished.text(), "0123456789");
        assert_eq!(finished.error_text(), "oops\n");
        assert_eq!((finished.code, finished.truncated), (Some(3), true));
    }

    #[tokio::test]
    async fn stops_what_the_program_started() {
        let mark = std::env::temp_dir().join(format!("slop-tree-{}", std::process::id()));
        let script = format!("(sleep 0.6; touch '{}') & wait", mark.display());
        assert!(
            run(shell(&script), None, limits(100))
                .await
                .unwrap()
                .is_none()
        );
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(!mark.exists());
    }
}
