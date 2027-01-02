//! One shell in a pseudo terminal: starting it, its output and end, and stopping everything it
//! started.

use crate::db::Failure;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// How long a shell gets to end by itself before it is forced.
const GRACE: Duration = Duration::from_secs(1);
/// Something the shell left behind can hold the terminal open for ever.
const LAST_OUTPUT: Duration = Duration::from_millis(500);
const STACK: usize = 256 * 1024;

pub enum Output {
    Text(String),
    Exit { code: i64, signal: Option<i64> },
}

/// A program to try as the shell, with its options.
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    pub program: String,
    pub options: Vec<String>,
}

pub struct Launch<'a> {
    pub shells: &'a [Shell],
    pub folder: &'a str,
    pub environment: &'a [(OsString, OsString)],
    pub cols: u16,
    pub rows: u16,
}

type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

pub struct Process {
    pub pid: u32,
    pub shell: String,
    input: mpsc::Sender<Vec<u8>>,
    master: Master,
    ended: Arc<AtomicBool>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        ..PtySize::default()
    }
}

/// PowerShell reads what programs print with the console's old code page, which breaks UTF-8.
const POWERSHELL_UTF8: &str =
    "[Console]::OutputEncoding = $OutputEncoding = [System.Text.UTF8Encoding]::new()";

/// The options a shell needs, by its name.
fn shell(program: &str, windows: bool) -> Shell {
    let separators: &[char] = if windows { &['/', '\\'] } else { &['/'] };
    let name = program.rsplit(separators).next().unwrap_or(program);
    let options: &[&str] = match (windows, name.to_lowercase().as_str()) {
        (true, "pwsh.exe" | "powershell.exe") => {
            &["-NoLogo", "-NoExit", "-Command", POWERSHELL_UTF8]
        }
        (true, "bash.exe" | "bash") => &["--login", "-i"],
        (false, "zsh") if cfg!(target_os = "macos") => &["-l", "-o", "nopromptsp"],
        (false, "zsh") => &["-o", "nopromptsp"],
        (false, "bash") if cfg!(target_os = "macos") => &["-l"],
        _ => &[],
    };
    Shell {
        program: program.to_owned(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
    }
}

/// The shells to try, best first: the one chosen, the usual one, then whatever the system has.
pub fn shells(windows: bool, variable: impl Fn(&str) -> Option<String>) -> Vec<Shell> {
    let filled = |name: &str| variable(name).filter(|value| !value.trim().is_empty());
    let chosen = filled("T3CODE_TERMINAL_SHELL").map(|program| program.trim().to_owned());
    let programs = if windows {
        let system = filled("SystemRoot")
            .or_else(|| filled("windir"))
            .unwrap_or_else(|| "C:\\Windows".into());
        let system = system.trim().trim_end_matches(['\\', '/']);
        vec![
            chosen,
            Some("pwsh.exe".into()),
            Some(format!(
                "{system}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
            )),
            Some("powershell.exe".into()),
            filled("ComSpec"),
            Some(format!("{system}\\System32\\cmd.exe")),
            Some("cmd.exe".into()),
        ]
    } else {
        vec![
            chosen,
            filled("SHELL"),
            Some("/bin/zsh".into()),
            Some("/bin/bash".into()),
            Some("/bin/sh".into()),
            Some("zsh".into()),
            Some("bash".into()),
            Some("sh".into()),
        ]
    };
    let mut found: Vec<Shell> = Vec::new();
    for program in programs.into_iter().flatten() {
        let next = shell(&program, windows);
        if !found.contains(&next) {
            found.push(next);
        }
    }
    found
}

/// Joins characters that arrive in two pieces.
#[derive(Default)]
struct Decoder(Vec<u8>);

impl Decoder {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.0.extend_from_slice(bytes);
        let whole = match std::str::from_utf8(&self.0) {
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => {
                // Something here is not UTF-8. Only a character that may still be whole waits.
                let end = self.0.len();
                let start = (end.saturating_sub(3)..end).find(|at| {
                    matches!(std::str::from_utf8(&self.0[*at..]),
                        Err(error) if error.error_len().is_none() && error.valid_up_to() == 0)
                });
                start.unwrap_or(end)
            }
            Ok(_) => self.0.len(),
        };
        let rest = self.0.split_off(whole);
        let text = String::from_utf8_lossy(&self.0).into_owned();
        self.0 = rest;
        text
    }
}

/// What Windows sends before the shell's own first output. It asks where the cursor is, and no
/// program starts until it hears. The answer is "at the top", so what an earlier shell left on
/// the screen first moves up, where it can still be read.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Default)]
struct WindowsStart {
    held: String,
    done: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl WindowsStart {
    const MOVE_UP: &str = "\u{1b}[22J\u{1b}[H";

    /// The text to pass on, and whether Windows waits for the cursor's place.
    fn push(&mut self, text: String) -> (String, bool) {
        if self.done {
            return (text, false);
        }
        self.held += &text;
        let mut at = 0;
        while let Some(rest) = self.held.get(at..).filter(|rest| !rest.is_empty()) {
            let end = match rest.as_bytes() {
                [0x1b] => None,
                [0x1b, b'[', body @ ..] => {
                    let end = body.iter().position(|byte| (0x40..=0x7e).contains(byte));
                    end.map(|end| end + 3)
                }
                [0x1b, b']', body @ ..] => {
                    let end = body.iter().position(|byte| matches!(byte, 0x07 | b'\\'));
                    end.map(|end| end + 3)
                }
                _ => {
                    self.done = true;
                    break;
                }
            };
            let Some(end) = end else {
                self.done = rest.len() > 256;
                break;
            };
            match &rest[..end] {
                "\u{1b}[6n" => {
                    self.held.replace_range(at..at + end, Self::MOVE_UP);
                    self.done = true;
                    return (std::mem::take(&mut self.held), true);
                }
                "\u{1b}[2J" => {
                    self.held.replace_range(at..at + end, "\u{1b}[22J");
                    self.done = true;
                }
                _ => {}
            }
            at += end;
        }
        let rest = if self.done {
            String::new()
        } else {
            self.held.split_off(at)
        };
        (std::mem::replace(&mut self.held, rest), false)
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), Failure> {
    let builder = std::thread::Builder::new()
        .name(name.into())
        .stack_size(STACK);
    builder.spawn(work)?;
    Ok(())
}

fn exit_of(child: &mut Box<dyn Child + Send + Sync>) -> Output {
    #[cfg(unix)]
    if let Some(child) = (&mut **child as &mut dyn Child).downcast_mut::<std::process::Child>() {
        use std::os::unix::process::ExitStatusExt;
        let status = child.wait().ok();
        return Output::Exit {
            code: status.and_then(|status| status.code()).unwrap_or(0).into(),
            signal: Some(
                status
                    .and_then(|status| status.signal())
                    .unwrap_or(0)
                    .into(),
            ),
        };
    }
    Output::Exit {
        code: child.wait().map_or(1, |status| status.exit_code().into()),
        signal: None,
    }
}

impl Process {
    /// Starts the first shell that this computer has. `output` hears everything it prints and,
    /// last, how it ended.
    pub fn start(
        launch: &Launch,
        output: impl Fn(Output) + Send + Sync + 'static,
    ) -> Result<Self, Failure> {
        let mut tried = Vec::new();
        for shell in launch.shells {
            match Self::spawn(shell, launch) {
                Ok((pair, child)) => return Self::follow(shell, pair, child, output),
                Err(error) => {
                    eprintln!("A terminal shell did not start: {error}");
                    tried.push(std::iter::once(&shell.program).chain(&shell.options));
                }
            }
        }
        let tried: Vec<_> = tried
            .into_iter()
            .map(|words| words.cloned().collect::<Vec<_>>().join(" "))
            .collect();
        Err(format!(
            "Failed to spawn PTY process with terminal-manager. Tried shells: {}.",
            tried.join(", ")
        )
        .into())
    }

    #[allow(clippy::type_complexity)]
    fn spawn(
        shell: &Shell,
        launch: &Launch,
    ) -> Result<(Box<dyn MasterPty + Send>, Box<dyn Child + Send + Sync>), Failure> {
        let pair = native_pty_system().openpty(size(launch.cols, launch.rows))?;
        let mut command = CommandBuilder::new(&shell.program);
        command.args(&shell.options);
        command.cwd(launch.folder);
        command.env_clear();
        for (name, value) in launch.environment {
            command.env(name, value);
        }
        let child = pair.slave.spawn_command(command)?;
        Ok((pair.master, child))
    }

    fn follow(
        shell: &Shell,
        master: Box<dyn MasterPty + Send>,
        mut child: Box<dyn Child + Send + Sync>,
        output: impl Fn(Output) + Send + Sync + 'static,
    ) -> Result<Self, Failure> {
        let pid = child.process_id().ok_or("the shell has no process id")?;
        let mut reader = master.try_clone_reader()?;
        let mut writer = master.take_writer()?;
        let master: Master = Arc::new(Mutex::new(Some(master)));
        let ended = Arc::new(AtomicBool::new(false));
        let output = Arc::new(output);
        let (input, typed) = mpsc::channel::<Vec<u8>>();
        let (drained, no_more) = mpsc::channel::<()>();
        // Typing waits on a thread of its own, because a busy program can leave it unread.
        thread("terminal-input", move || {
            for bytes in typed {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    return;
                }
            }
        })?;
        let printed = output.clone();
        #[cfg(windows)]
        let answer = input.clone();
        thread("terminal-output", move || {
            let mut decoder = Decoder::default();
            #[cfg(windows)]
            let mut start = WindowsStart::default();
            let mut bytes = vec![0; 8 * 1024];
            // Reading fails, rather than ends, once every program has left the terminal.
            while let Ok(count @ 1..) = reader.read(&mut bytes) {
                let text = decoder.push(&bytes[..count]);
                #[cfg(windows)]
                let text = {
                    let (text, asked) = start.push(text);
                    if asked {
                        let _ = answer.send(b"\x1b[1;1R".to_vec());
                    }
                    text
                };
                if !text.is_empty() {
                    printed(Output::Text(text));
                }
            }
            drop(drained);
        })?;
        let (closing, over) = (master.clone(), ended.clone());
        thread("terminal-end", move || {
            let exit = exit_of(&mut child);
            over.store(true, Ordering::Release);
            // On Windows the output ends only when the terminal is closed.
            if cfg!(windows) {
                drop(
                    closing
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .take(),
                );
            }
            let _ = no_more.recv_timeout(LAST_OUTPUT);
            output(exit);
        })?;
        Ok(Process {
            pid,
            shell: shell.program.clone(),
            input,
            master,
            ended,
        })
    }

    pub fn write(&self, bytes: Vec<u8>) -> Result<(), Failure> {
        self.input
            .send(bytes)
            .map_err(|_| "the terminal is closed".into())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), Failure> {
        let master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(master) = &*master {
            master.resize(size(cols, rows))?;
        }
        Ok(())
    }

    /// The group of programs that now has the terminal, where the system knows such groups.
    pub fn foreground(&self) -> Option<u32> {
        #[cfg(unix)]
        return self
            .master
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .process_group_leader()
            .and_then(|group| u32::try_from(group).ok());
        #[cfg(not(unix))]
        None
    }

    /// Ends the shell and what it started, and waits until it is gone.
    pub fn stop(self) {
        self.stop_programs();
        // The shell's own thread notices the end. Closing the terminal takes it from the rest.
        drop(
            self.master
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }

    fn wait(&self, limit: Duration) -> bool {
        let start = Instant::now();
        while !self.ended.load(Ordering::Acquire) {
            if start.elapsed() > limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[cfg(unix)]
    fn stop_programs(&self) {
        use nix::sys::signal::{Signal, kill};
        use nix::unistd::Pid;
        let Ok(pid) = i32::try_from(self.pid) else {
            return;
        };
        let send = |signal| {
            !self.ended.load(Ordering::Acquire) && kill(Pid::from_raw(pid), signal).is_ok()
        };
        // A shell ignores the second signal, but passes the first on to its jobs.
        send(Signal::SIGHUP);
        if send(Signal::SIGTERM) && !self.wait(GRACE) {
            send(Signal::SIGKILL);
            self.wait(GRACE);
        }
    }

    /// Windows has no signals. Every program in the tree is ended, except apps with a window of
    /// their own, such as an editor that was opened from the terminal.
    #[cfg(windows)]
    fn stop_programs(&self) {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let mut system = sysinfo::System::new();
        // A program can start another one while the first ones end.
        let mut marked = Vec::new();
        for _ in 0..3 {
            let details = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, details);
            let list: Vec<_> = system
                .processes()
                .values()
                .map(|process| Entry {
                    pid: process.pid().as_u32(),
                    parent: process.parent().map_or(0, |pid| pid.as_u32()),
                    started: process.start_time(),
                })
                .collect();
            let below = tree(&list, self.pid, |pid| {
                system
                    .process(Pid::from_u32(pid))
                    .and_then(|process| process.exe())
                    .is_some_and(|exe| has_window(exe) && !console_host(exe))
            });
            let mut any = false;
            for pid in below {
                if let Some(process) = system.process(Pid::from_u32(pid)) {
                    let started = process.start_time();
                    if process.kill() {
                        any = true;
                        if marked.iter().all(|(id, _)| *id != pid) {
                            marked.push((pid, started));
                        }
                    }
                }
            }
            if !any || gone(&mut system, &marked, Duration::from_millis(50)) {
                break;
            }
        }
        gone(&mut system, &marked, GRACE);
        self.wait(GRACE);
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
struct Entry {
    pid: u32,
    parent: u32,
    started: u64,
}

/// True once every process we ended has left. Windows gives that number to a new process, and a
/// later start time is that other process.
#[cfg(windows)]
fn gone(system: &mut sysinfo::System, marked: &[(u32, u64)], limit: Duration) -> bool {
    use sysinfo::{Pid, ProcessesToUpdate};
    let start = Instant::now();
    loop {
        system.refresh_processes(ProcessesToUpdate::All, true);
        let alive = marked.iter().any(|(pid, started)| {
            system
                .process(Pid::from_u32(*pid))
                .is_some_and(|process| process.start_time() == *started)
        });
        if !alive {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A process and all below it. Windows gives the number of an ended process to a new one, so a
/// child that is older than its parent is someone else's.
#[cfg_attr(not(windows), allow(dead_code))]
fn tree(list: &[Entry], root: u32, leave: impl Fn(u32) -> bool) -> Vec<u32> {
    let mut found = Vec::new();
    let mut open: Vec<_> = list.iter().filter(|entry| entry.pid == root).collect();
    while let Some(parent) = open.pop() {
        found.push(parent.pid);
        open.extend(list.iter().filter(|entry| {
            entry.parent == parent.pid
                && entry.started >= parent.started
                && !found.contains(&entry.pid)
                && !leave(entry.pid)
        }));
    }
    found
}

/// `conhost` and `OpenConsole` are the terminal's own window, not an editor the user opened.
#[cfg(windows)]
fn console_host(program: &Path) -> bool {
    let Some(name) = program.file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case("conhost") || name.eq_ignore_ascii_case("openconsole")
}

/// Whether a Windows program is an app with windows, which its file says.
#[cfg_attr(not(windows), allow(dead_code))]
fn has_window(program: &Path) -> bool {
    use std::io::{Seek, SeekFrom};
    let read = || -> std::io::Result<bool> {
        let mut file = std::fs::File::open(program)?;
        let mut place = [0; 4];
        file.seek(SeekFrom::Start(0x3c))?;
        file.read_exact(&mut place)?;
        let header = u64::from(u32::from_le_bytes(place));
        let mut kind = [0; 2];
        file.seek(SeekFrom::Start(header + 0x5c))?;
        file.read_exact(&mut kind)?;
        Ok(u16::from_le_bytes(kind) == 2)
    };
    read().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_characters_and_replaces_what_is_not_text() {
        let mut decoder = Decoder::default();
        let bytes = "aé😀".as_bytes();
        let joined: String = bytes.iter().map(|byte| decoder.push(&[*byte])).collect();
        assert_eq!(joined, "aé😀");
        assert_eq!(decoder.push(b"\xffb\xc3"), "\u{fffd}b");
        assert_eq!(decoder.push(b"\xa9"), "é");
    }

    #[test]
    fn answers_windows_before_a_shell_can_start() {
        let mut start = WindowsStart::default();
        assert_eq!(
            start.push("\u{1b}[?9001h\u{1b}[?10".into()).0,
            "\u{1b}[?9001h"
        );
        assert_eq!(start.push("04h\u{1b}[6".into()).0, "\u{1b}[?1004h");
        let (text, asked) = start.push("nPS>".into());
        assert!(asked);
        assert_eq!(text, "\u{1b}[22J\u{1b}[HPS>");
        assert_eq!(start.push("\u{1b}[6n".into()), ("\u{1b}[6n".into(), false));

        let mut start = WindowsStart::default();
        assert_eq!(
            start.push("\u{1b}[2J\u{1b}[m\u{1b}[HPS>\u{1b}[2J".into()).0,
            "\u{1b}[22J\u{1b}[m\u{1b}[HPS>\u{1b}[2J"
        );
        let mut start = WindowsStart::default();
        assert_eq!(start.push("PS>".into()), ("PS>".into(), false));
    }

    #[test]
    fn prefers_the_chosen_shell_and_then_powershell() {
        let none = |_: &str| None;
        let names = |shells: Vec<Shell>| -> Vec<String> {
            shells.into_iter().map(|shell| shell.program).collect()
        };
        let windows = shells(true, none);
        assert_eq!(windows[0].options[0], "-NoLogo");
        assert_eq!(
            names(windows),
            [
                "pwsh.exe",
                "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe",
                "powershell.exe",
                "C:\\Windows\\System32\\cmd.exe",
                "cmd.exe"
            ]
        );
        let git = "C:\\Program Files\\Git\\bin\\bash.exe";
        let chosen = shells(true, |name| {
            (name == "T3CODE_TERMINAL_SHELL").then(|| git.into())
        });
        assert_eq!(
            chosen[0],
            Shell {
                program: git.into(),
                options: vec!["--login".into(), "-i".into()]
            }
        );
    }

    #[test]
    fn finds_the_whole_tree_and_nothing_else() {
        let entry = |pid, parent, started| Entry {
            pid,
            parent,
            started,
        };
        let list = [
            entry(1, 0, 1),
            entry(10, 1, 5),
            entry(11, 10, 6),
            entry(12, 11, 7),
            entry(13, 10, 6),
            entry(14, 13, 8),
            // Its parent's number was used before.
            entry(15, 12, 2),
            // Points at itself, as the idle process does.
            entry(16, 16, 0),
        ];
        let mut found = tree(&list, 10, |pid| pid == 13);
        found.sort_unstable();
        assert_eq!(found, [10, 11, 12]);
        assert!(tree(&list, 99, |_| false).is_empty());
    }

    #[test]
    fn tells_an_app_with_windows_from_a_console_program() {
        let file = std::env::temp_dir().join(format!("slop-exe-{}", std::process::id()));
        let mut program = vec![0_u8; 0x200];
        program[0x3c] = 0x80;
        for (kind, window) in [(2, true), (3, false)] {
            program[0x80 + 0x5c] = kind;
            std::fs::write(&file, &program).unwrap();
            assert_eq!(has_window(&file), window);
        }
        std::fs::remove_file(&file).unwrap();
        assert!(!has_window(&file));
    }

    #[cfg(windows)]
    #[test]
    fn tells_a_console_host_from_another_program() {
        assert!(console_host(Path::new(r"C:\Windows\System32\conhost.exe")));
        assert!(console_host(Path::new(
            r"C:\Windows\System32\OpenConsole.exe"
        )));
        assert!(!console_host(Path::new(r"C:\Windows\notepad.exe")));
    }
}
