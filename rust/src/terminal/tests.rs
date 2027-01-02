//! Terminals with a real shell: `sh`, and `cmd` on Windows.

use super::*;
use crate::rpc::test_reply;
use tokio::sync::mpsc::Receiver;

struct Lab {
    folder: PathBuf,
    terminals: Terminals,
}

impl Lab {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("slop-term-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let terminals = Terminals::new(&folder).unwrap();
        Lab { folder, terminals }
    }

    fn input(&self, more: Value) -> Value {
        let input = json!({
            "threadId": "t", "terminalId": "term-1", "cwd": self.folder,
            "env": {
                "T3CODE_TERMINAL_SHELL": std::env::var("SLOP_TEST_SHELL")
                    .unwrap_or_else(|_| if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }.into()),
                "PS1": "$ ",
            },
        });
        merge(input, more)
    }

    async fn call(&self, method: &str, more: Value) -> Result<String, Value> {
        self.call_as(1, method, more).await
    }

    async fn call_as(&self, viewer: u64, method: &str, more: Value) -> Result<String, Value> {
        let (reply, _out) = test_reply(viewer);
        let input = self.input(more);
        self.terminals.handle(method, input, &reply).await.unwrap()
    }

    /// A window that shows the terminal, and what it gets.
    fn window(&self, viewer: u64, more: Value) -> (tokio::task::JoinHandle<()>, Receiver<String>) {
        let (reply, out) = test_reply(viewer);
        let (terminals, input) = (self.terminals.clone(), self.input(more));
        let task = tokio::spawn(async move {
            let _ = terminals.handle("terminal.attach", input, &reply).await;
        });
        (task, out)
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.terminals.stop_all();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[cfg(unix)]
async fn next(out: &mut Receiver<String>) -> Value {
    try_next(out).await.expect("the terminal said nothing")
}

async fn try_next(out: &mut Receiver<String>) -> Option<Value> {
    let frame = tokio::time::timeout(Duration::from_secs(10), out.recv()).await;
    let frame = frame.ok()??;
    Some(serde_json::from_str::<Value>(&frame).unwrap()["values"][0].take())
}

/// Reads until the output holds a text.
async fn until(out: &mut Receiver<String>, wanted: &str) -> String {
    let mut all = String::new();
    while !all.contains(wanted) {
        let Some(event) = try_next(out).await else {
            panic!("no {wanted:?} in {all:?}");
        };
        all += event["data"].as_str().unwrap_or_default();
        all += event["snapshot"]["history"].as_str().unwrap_or_default();
    }
    all
}

/// Names of the same processes that are still running. A reused process number does not count.
#[cfg(windows)]
async fn windows_still(family: &[(u32, Option<u64>)]) -> Vec<String> {
    let end = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let mut system = sysinfo::System::new();
        system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let left: Vec<String> = family
            .iter()
            .filter_map(|(pid, started)| {
                let process = system.process(sysinfo::Pid::from_u32(*pid))?;
                started
                    .is_none_or(|started| process.start_time() == started)
                    .then(|| format!("{} ({pid})", process.name().to_string_lossy()))
            })
            .collect();
        if left.is_empty() || std::time::Instant::now() >= end {
            return left;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

#[cfg(unix)]
fn is_alive(pid: u64) -> bool {
    if cfg!(target_os = "macos") {
        let state = std::process::Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output();
        let state = state.unwrap().stdout;
        return !state.is_empty() && !state.starts_with(b"Z");
    }
    // A process that ended but was not collected yet still has a folder.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|stat| !stat.rsplit(") ").next().unwrap_or("Z").starts_with('Z'))
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn types_reads_resizes_and_ends() {
    let lab = Lab::new("basic");
    let (window, mut out) = lab.window(1, json!({ "cols": 90, "rows": 20 }));
    let first = next(&mut out).await;
    assert_eq!(first["type"], "snapshot");
    assert_eq!(first["snapshot"]["status"], "running");
    lab.call(
        "terminal.write",
        json!({ "data": "stty size; echo a$((1+1))b\n" }),
    )
    .await
    .unwrap();
    assert!(until(&mut out, "a2b").await.contains("20 90"));
    // A second, narrower window makes it narrower for both, until it leaves.
    let (other, mut narrow) = lab.window(2, json!({ "cols": 40, "rows": 50 }));
    next(&mut narrow).await;
    lab.call("terminal.write", json!({ "data": "stty size\n" }))
        .await
        .unwrap();
    until(&mut narrow, "20 40").await;
    other.abort();
    let _ = other.await;
    lab.call("terminal.write", json!({ "data": "stty size\n" }))
        .await
        .unwrap();
    until(&mut out, "20 90").await;

    lab.call("terminal.write", json!({ "data": "exit 3\n" }))
        .await
        .unwrap();
    let ended = loop {
        let event = next(&mut out).await;
        if event["type"] == "exited" {
            break event;
        }
    };
    assert_eq!(
        (&ended["exitCode"], &ended["exitSignal"]),
        (&json!(3), &json!(0))
    );
    // Typing into an ended terminal does nothing, and asking to start it again works.
    lab.call("terminal.write", json!({ "data": "x" }))
        .await
        .unwrap();
    let again = lab.call("terminal.open", json!({})).await.unwrap();
    let again: Value = serde_json::from_str(&again).unwrap();
    assert_eq!(again["status"], "running");
    // The new prompt may be there already, but nothing of the old shell.
    assert!(!again["history"].as_str().unwrap().contains("exit 3"));
    window.abort();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn closing_ends_the_programs_and_can_delete_the_text() {
    let lab = Lab::new("close");
    let (_window, mut out) = lab.window(1, json!({}));
    next(&mut out).await;
    lab.call(
        "terminal.write",
        json!({ "data": "sleep 1000 & echo job=$!=; trap '' TERM HUP; echo ready=; sleep 1001\n" }),
    )
    .await
    .unwrap();
    let text = until(&mut out, "ready=\r").await;
    let job = text
        .split("job=")
        .filter_map(|part| part.split('=').next()?.parse().ok());
    let job: u64 = job.last().unwrap();
    let slot = lab.terminals.found(&("t".into(), "term-1".into())).unwrap();
    let shell: u64 = lock(&slot.state)
        .session
        .as_ref()
        .unwrap()
        .pid()
        .unwrap()
        .into();
    assert!(is_alive(job) && is_alive(shell));
    let file = lab.terminals.file(&slot.key);
    lab.call("terminal.close", json!({})).await.unwrap();
    // This shell refuses to end, so it was forced.
    assert!(!is_alive(shell));
    assert!(std::fs::read_to_string(&file).unwrap().contains("ready="));
    // The text comes back in a new terminal, and goes when asked.
    let (_window, mut out) = lab.window(1, json!({}));
    until(&mut out, "ready=\r").await;
    lab.call(
        "terminal.close",
        json!({ "terminalId": null, "deleteHistory": true }),
    )
    .await
    .unwrap();
    assert!(!file.exists());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_window_gets_the_newest_screen() {
    let lab = Lab::new("slow");
    let (_window, mut out) = lab.window(1, json!({ "maxHistoryBytes": 5000 }));
    next(&mut out).await;
    // Far more than what waits for a window that does not read.
    lab.call(
        "terminal.write",
        json!({ "data": "seq 1 3000000; echo the=$((1))end\n" }),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    let mut pictures = 0;
    loop {
        let event = next(&mut out).await;
        let picture = event["snapshot"]["history"].as_str();
        pictures += usize::from(picture.is_some());
        assert!(picture.is_none_or(|text| text.len() <= 5000));
        let text = picture.or(event["data"].as_str()).unwrap_or_default();
        if text.contains("the=1end\r") {
            break;
        }
    }
    assert!(pictures > 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_paste_in_parts_stays_whole() {
    let lab = Lab::new("paste");
    let (_one, mut out) = lab.window(1, json!({}));
    let (_two, mut other) = lab.window(2, json!({}));
    next(&mut out).await;
    next(&mut other).await;
    let part = |phase: &str, data: &str| json!({ "plainWrite": phase, "data": data });
    lab.call("terminal.write", part("start", "echo on"))
        .await
        .unwrap();
    let late = lab.call_as(2, "terminal.write", json!({ "data": "echo tw$((1))o\n" }));
    let rest = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        lab.call("terminal.write", part("continue", "$((2))"))
            .await
            .unwrap();
        lab.call("terminal.write", part("end", "e\n"))
            .await
            .unwrap();
    };
    let (late, ()) = tokio::join!(late, rest);
    late.unwrap();
    let text = until(&mut out, "tw1o").await;
    assert!(text.contains("on2e\r\n"), "{text}");
    // Only the owner goes on with a paste, and only one that has begun.
    assert!(lab.call("terminal.write", part("end", "x")).await.is_err());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn one_window_answers_a_program() {
    let lab = Lab::new("answers");
    let (_one, mut out) = lab.window(1, json!({}));
    let (two, mut other) = lab.window(2, json!({}));
    next(&mut out).await;
    next(&mut other).await;
    lab.call("terminal.write", json!({ "data": "cat -v\n" }))
        .await
        .unwrap();
    until(&mut out, "cat -v\r\n").await;
    let answer = |data: &str| json!({ "data": data, "reply": true });
    lab.call_as(2, "terminal.write", answer("two\n"))
        .await
        .unwrap();
    lab.call_as(1, "terminal.write", answer("one\n"))
        .await
        .unwrap();
    lab.call_as(9, "terminal.write", answer("nine\n"))
        .await
        .unwrap();
    lab.call("terminal.write", json!({ "data": "over\n" }))
        .await
        .unwrap();
    let mut text = until(&mut out, "over").await;
    // Once as it is typed and once from the program, after which nothing else can come.
    while text.matches("over").count() < 2 {
        text += &until(&mut out, "over").await;
    }
    assert!(text.contains("two") && !text.contains("one") && !text.contains("nine"));
    // When it leaves, the next one takes its place.
    two.abort();
    let _ = two.await;
    lab.call_as(1, "terminal.write", answer("one\n"))
        .await
        .unwrap();
    until(&mut out, "one").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn refuses_what_the_contract_refuses() {
    let lab = Lab::new("limits");
    let (reply, _out) = test_reply(1);
    for more in [
        json!({ "threadId": " " }),
        json!({ "terminalId": "x".repeat(129) }),
        json!({ "terminalId": null }),
        json!({ "cols": 0 }),
        json!({ "rows": 501 }),
        json!({ "cwd": "  " }),
        json!({ "cwd": "/tmp\u{0}/x" }),
        json!({ "env": { "A=B": "x" } }),
        json!({ "env": { "1A": "x" } }),
        json!({ "env": { "A": "x\u{0}y" } }),
        json!({ "data": "x".repeat(MAX_WRITE + 1) }),
        json!({ "cols": "typed" }),
    ] {
        let input = lab.input(more.clone());
        let result = lab.terminals.handle("terminal.open", input, &reply).await;
        let error = result.expect("nothing for the log").unwrap_err();
        // What was sent can be typed text, so the answer does not repeat it.
        assert_eq!(
            error["defect"]["message"],
            "The terminal request is not valid."
        );
    }
    let error = lab
        .call("terminal.open", json!({ "cwd": "/no/such" }))
        .await;
    assert_eq!(
        error.unwrap_err()["error"]["_tag"],
        "TerminalCwdNotFoundError"
    );
    let error = lab
        .call("terminal.open", json!({ "cwd": "/etc/passwd" }))
        .await;
    assert_eq!(
        error.unwrap_err()["error"]["_tag"],
        "TerminalCwdNotDirectoryError"
    );
    // Looking at a terminal never starts one.
    let error = lab.call("terminal.observe", json!({})).await;
    assert_eq!(
        error.unwrap_err()["error"]["_tag"],
        "TerminalSessionLookupError"
    );
    assert!(lab.terminals.slots_of(None).is_empty());
}

#[test]
fn a_thread_name_cannot_leave_the_history_folder() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let lab = Lab::new("names");
    let file = |thread: &str, terminal: &str| {
        let file = lab.terminals.file(&(thread.into(), terminal.into()));
        assert_eq!(file.parent(), Some(lab.terminals.0.folder.as_path()));
        file.file_name().unwrap().to_string_lossy().into_owned()
    };
    // The names the original gives.
    assert_eq!(file("lab-thread", "term-1"), "terminal_bGFiLXRocmVhZA.log");
    assert_eq!(
        file("lab-thread", "term-2"),
        "terminal_bGFiLXRocmVhZA_dGVybS0y.log"
    );
    assert!(!file("../../etc/passwd", "..\\x").contains(['/', '\\']));
    let long = file(&"x/".repeat(200), "y");
    assert!(long.starts_with("terminal_sha256.") && long.len() <= MAX_FILE_NAME);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_thread_takes_every_history_of_it() {
    let lab = Lab::new("histories");
    let folder = lab.terminals.0.folder.clone();
    let key = |thread: &str, terminal: &str| (thread.to_owned(), terminal.to_owned());
    let long = "x".repeat(128);
    let names = |thread: &str| {
        let mut names = vec![first_name(thread).unwrap()];
        for terminal in ["term-1", "term-2", &long] {
            names.push(file_name(&key(thread, terminal)));
        }
        names
    };
    assert!(names("t")[3].starts_with("terminal_sha256."));
    for name in [names("t"), names("other")].concat() {
        std::fs::write(folder.join(name), "text").unwrap();
    }
    // Text under the first name that a terminal had is found and gets the name of now.
    std::fs::remove_file(folder.join(file_name(&key("t", "term-1")))).unwrap();
    let read = lab.terminals.read_history(&key("t", "term-1"));
    assert_eq!(read.unwrap(), "text");
    assert!(folder.join(file_name(&key("t", "term-1"))).exists());
    std::fs::write(folder.join(first_name("t").unwrap()), "text").unwrap();

    let whole = json!({ "threadId": "t", "deleteHistory": true });
    lab.terminals
        .close(&Input::read(whole, "terminal.close").unwrap());
    let there = |name: &String| folder.join(name).exists();
    assert!(!names("t").iter().any(there));
    assert!(names("other").iter().all(there));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ended_terminal_that_someone_opens_again_stays() {
    let lab = Lab::new("oldest");
    for at in 0..=MAX_INACTIVE {
        let slot = lab.terminals.slot(&(format!("t{at:03}"), "term-1".into()));
        lock(&slot.state).session = Some(Session {
            cwd: String::new(),
            worktree: None,
            status: Status::Exited,
            run: 1,
            process: None,
            history: History::new(""),
            sanitizer: Sanitizer::default(),
            generation: String::new(),
            exit: (None, None),
            updated: format!("{at:03}"),
            sequence: 0,
            typed: 0,
            cols: 0,
            rows: 0,
            running: Running::default(),
            environment: BTreeMap::new(),
            unset: Vec::new(),
            stop_on_settle: false,
            error: None,
        });
    }
    let oldest = ("t000".to_owned(), "term-1".to_owned());
    let turn = lab.terminals.turn("t000");
    let opening = lock(&turn);
    lab.terminals.drop_oldest();
    assert_eq!(lab.terminals.slots_of(None).len(), MAX_INACTIVE + 1);
    drop(opening);
    lab.terminals.drop_oldest();
    assert_eq!(lab.terminals.slots_of(None).len(), MAX_INACTIVE);
    assert!(lab.terminals.found(&oldest).is_none());
}

#[test]
fn labels_are_the_ones_of_the_original() {
    assert_eq!(plain_label("term-2"), "Terminal 2");
    assert_eq!(
        plain_label("terminal-3-0f88e1e7-7365-439f-821b-f7a272771a59"),
        "Terminal 3"
    );
    assert_eq!(plain_label("term-3-zz"), "term-3-zz");
    assert_eq!(plain_label("setup"), "setup");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn shows_the_command_and_keeps_busy_terminals_open() {
    let lab = Lab::new("busy");
    let (_window, mut out) = lab.window(1, json!({}));
    next(&mut out).await;
    lab.call("terminal.write", json!({ "data": "sleep 30\n" }))
        .await
        .unwrap();
    let busy = loop {
        let event = next(&mut out).await;
        if event["type"] == "activity" && event["hasRunningSubprocess"] == true {
            break event;
        }
    };
    assert_eq!(busy["label"], "sleep");
    let terminals = lab.terminals.clone();
    let settle = move || {
        terminals.close_on_settle("t");
        (terminals.is_busy("t"), terminals.slots_of(None).len())
    };
    assert_eq!(
        tokio::task::spawn_blocking(settle.clone()).await.unwrap(),
        (true, 1)
    );
    lab.call("terminal.write", json!({ "data": "\u{3}" }))
        .await
        .unwrap();
    until(&mut out, "$ ").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!tokio::task::spawn_blocking(settle).await.unwrap().0);
    assert_eq!(
        lab.terminals
            .slots_of(None)
            .iter()
            .filter(|slot| lock(&slot.state).session.is_some())
            .count(),
        0
    );
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_windows_shell_starts_types_and_takes_its_programs_along() {
    let lab = Lab::new("windows");
    // Nobody watches yet, so the server itself must tell Windows where the cursor is.
    lab.call("terminal.open", json!({})).await.unwrap();
    let (_window, mut out) = lab.window(1, json!({ "cols": 90, "rows": 20 }));
    let write = |data: &str| json!({ "data": data });
    lab.call("terminal.write", write("set /a 40+2\r"))
        .await
        .unwrap();
    until(&mut out, "42").await;
    lab.call("terminal.write", write("echo %TERM_PROGRAM%=\r"))
        .await
        .unwrap();
    until(&mut out, "slop-factory=").await;
    // A program inside a program inside the shell.
    lab.call(
        "terminal.write",
        write("cmd /c \"cmd /k echo in%TERM_PROGRAM%\"\r"),
    )
    .await
    .unwrap();
    until(&mut out, "inslop-factory").await;
    let slot = lab.terminals.found(&("t".into(), "term-1".into())).unwrap();
    let shell = lock(&slot.state).session.as_ref().unwrap().pid().unwrap();
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut family = vec![(
        shell,
        system
            .process(sysinfo::Pid::from_u32(shell))
            .map(|process| process.start_time()),
    )];
    for (pid, process) in system.processes() {
        let parents = std::iter::successors(process.parent(), |pid| system.process(*pid)?.parent());
        if parents.take(5).any(|pid| pid.as_u32() == shell) {
            family.push((pid.as_u32(), Some(process.start_time())));
        }
    }
    // The `cmd /c` that started the inner program may already have ended.
    assert!(family.len() >= 2, "{family:?}");
    lab.call("terminal.close", json!({})).await.unwrap();
    let left = windows_still(&family).await;
    assert!(left.is_empty(), "{left:?}");
    let saved = std::fs::read_to_string(lab.terminals.file(&slot.key)).unwrap();
    assert!(saved.contains("inslop-factory"));
}
