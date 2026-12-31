//! Signing in to the agents of `agents.rs` beside Claude and Codex. Some do it over their protocol. The others get
//! their own command in a terminal that nobody sees, and what it says to open is shown here. One that asks more than
//! that gets a real terminal.

use super::super::accounts::{Account, GOOGLE};
use super::super::acp::{self, Line, Refused};
use super::super::program::{self, Program};
use super::super::providers;
use super::super::runs::text;
use super::{Folder, Running, SHORT, Said, Try, look_at_all};
use crate::App;
use crate::agents;
use crate::extra::process;
use portable_pty::{ChildKiller, CommandBuilder, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::time::Instant;

/// How long a command may take until it shows a page. After that it probably waits for keys.
const QUIET: Duration = Duration::from_secs(15);

/// The ways that the last look at an account found.
fn ways(app: &App, account: &Account) -> Vec<Value> {
    if account.driver == GOOGLE {
        let words = agents::of(GOOGLE).map_or(&[][..], |agent| agent.login);
        return vec![json!({
            "id": "login", "name": "Google account", "description": null, "type": "agent",
            "terminal": true, "own": true, "args": words,
        })];
    }
    let seen = providers::one(app, &account.id);
    seen["setup"]["methods"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The same for the app, without what only this file needs.
pub fn methods(app: &App, account: &Account) -> Value {
    let all = ways(app, account).into_iter().map(|way| {
        json!({ "id": way["id"], "name": way["name"], "description": way["description"], "type": "agent" })
    });
    all.collect()
}

pub fn can(app: &App, account: &Account) -> bool {
    !ways(app, account).is_empty()
}

/// Runs its command for signing out, or asks for it over the protocol.
pub async fn sign_out(account: &Account) -> Said<()> {
    let who = account.agent_name();
    let failed = || format!("Could not sign out of {who}.");
    let program = account.program()?;
    let words = agents::of(account.driver).map_or(&[][..], |agent| agent.logout);
    if !words.is_empty() {
        let mut command = program::command(&program);
        account.prepare(&mut command);
        command.args(words).current_dir(std::env::temp_dir());
        let limits = process::Limits {
            time: SHORT,
            bytes: 64 * 1024,
        };
        let done = process::run_whole(command, None, limits).await;
        let is_done = matches!(done, Ok(Some(done)) if done.code == Some(0));
        return is_done.then_some(()).ok_or_else(failed);
    }
    let work = async {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let command = acp::build_command(&program, account, &folder, false);
        let (running, mut output) = Running::start(command).ok()?;
        let mut line = Line {
            who,
            program: running.program(),
            heard: &mut output,
            next_id: &mut 1,
        };
        line.hello().await.ok()?;
        line.call("logout", json!({}), SHORT).await.ok()
    };
    let done = tokio::time::timeout(SHORT, work).await.ok().flatten();
    done.map(|_| ()).ok_or_else(failed)
}

impl Try {
    pub(super) async fn other(&mut self) -> Said<()> {
        let ways = ways(&self.app, &self.account);
        let way = ways.iter().find(|way| way["id"] == self.method.as_str());
        let way = way.ok_or("The agent did not offer this way to sign in.")?;
        if way["terminal"] == true {
            self.with_program(way).await?;
        } else {
            self.with_protocol().await?;
        }
        self.checking();
        look_at_all(&self.app, &self.account).await;
        if providers::is_signed_out(&self.app, &self.account.id) {
            let who = self.account.agent_name();
            return Err(format!(
                "{who} did not report a signed-in account. Start again."
            ));
        }
        Ok(())
    }

    fn page(&self, page: &str, code: Option<&str>, takes_code: bool) {
        self.ask(&match code {
            Some(code) => {
                json!({ "type": "deviceCode", "id": "deviceCode", "url": page, "userCode": code })
            }
            // The program opens the page itself, so this app does not open it a second time.
            None => json!({
                "type": "browser", "id": "browser", "url": page, "requiresConsent": false,
                "acceptsCallback": takes_code, "callbackKind": "code", "opensItself": self.here,
            }),
        });
    }

    /// The agent opens its page itself and answers once somebody signed in there.
    async fn with_protocol(&mut self) -> Said<()> {
        let who = self.account.agent_name();
        let program = self.account.program()?;
        let folder = Folder::new().map_err(|_| format!("Could not prepare {who}."))?;
        let place = folder.0.to_string_lossy().into_owned();
        let command = acp::build_command(&program, &self.account, &place, false);
        let (running, mut output) =
            Running::start(command).map_err(|_| format!("Could not start {who}."))?;
        let program: &Program = running.program();
        let mut next_id = 1;
        let mut line = Line {
            who,
            program,
            heard: &mut output,
            next_id: &mut next_id,
        };
        line.hello().await.map_err(|error| error.to_string())?;
        let waits = json!({ "phase": "waiting", "message": "Finish signing in in your browser." });
        self.sign_in.publish(&self.id, &waits);
        let method = json!({ "methodId": self.method });
        let asked = line.ask("authenticate", method, super::LIMIT);
        tokio::pin!(asked);
        let mut shown = None;
        loop {
            tokio::select! {
                done = &mut asked => return done.map(|_| ()).map_err(|refused| match refused {
                    Refused::Agent(error) if !text(&error, "message").is_empty() => {
                        format!("{who} could not finish: {}", text(&error, "message"))
                    }
                    _ => format!("{who} could not finish sign-in. Start again."),
                }),
                () = tokio::time::sleep(Duration::from_millis(400)) => {
                    // Some agents only write their page among their messages.
                    let said = Spoken::read(&program.complaint());
                    if said.page.is_some() && said.page != shown {
                        shown.clone_from(&said.page);
                        self.page(shown.as_deref().unwrap_or_default(), said.code.as_deref(), false);
                    }
                }
            }
        }
    }

    /// Runs the command that signs in, and shows its page or code.
    async fn with_program(&mut self, way: &Value) -> Said<()> {
        let program = self.account.program()?;
        let mut command = program::command(&program);
        self.account.prepare(&mut command);
        if way["own"] != true {
            command
                .args(self.account.acp_words())
                .args(&self.account.arguments);
        }
        let words = way["args"].as_array().into_iter().flatten();
        command
            .args(words.filter_map(Value::as_str))
            .current_dir(std::env::home_dir().unwrap_or_default());
        for (name, value) in way["env"].as_object().into_iter().flatten() {
            if let Some(value) = value.as_str() {
                command.env(name, value);
            }
        }
        let who = self.account.agent_name();
        let mut hidden =
            Hidden::start(&command).ok_or_else(|| format!("Could not start {who}."))?;
        let (mut said, mut shown) = (String::new(), Spoken::default());
        let mut pressed = false;
        let begun = Instant::now();
        loop {
            let waits = shown.page.is_none();
            tokio::select! {
                heard = hidden.heard.recv() => match heard {
                    Some(heard) => {
                        said.push_str(&heard);
                        let now = Spoken::read(&said);
                        if now.page.is_some() && now != shown {
                            shown = now;
                            let page = shown.page.as_deref().unwrap_or_default();
                            self.page(page, shown.code.as_deref(), shown.wants_code);
                        }
                        let lower = said.to_lowercase();
                        if !pressed && (lower.contains("press enter") || lower.contains("press return")) {
                            pressed = true;
                            hidden.write("\r");
                        }
                    }
                    None => {
                        return hidden.ended().await.then_some(())
                            .ok_or_else(|| format!("{who} could not finish sign-in. Start again."));
                    }
                },
                Some(answer) = self.answers.recv() => {
                    let code = answer.text.trim();
                    let fits = !code.is_empty() && code.len() <= super::LONGEST_CODE && !code.contains(char::is_control);
                    if fits {
                        hidden.write(&format!("{code}\r"));
                    }
                    let _ = answer.taken.send(
                        fits.then_some(()).ok_or_else(|| "Paste the code from the page, then try again.".to_owned()),
                    );
                }
                () = tokio::time::sleep_until(begun + QUIET), if waits => break,
            }
        }
        drop(hidden);
        self.in_a_window(&command).await
    }

    /// The command asks something that only a person can answer, so it gets a window of its own.
    async fn in_a_window(&mut self, command: &Command) -> Said<()> {
        let line = written(command);
        let folder = Folder::new().map_err(|error| error.to_string())?;
        let opened = self.here && open_window(&line, &folder.0);
        self.ask(&json!({
            "type": "terminal", "id": "terminal", "url": null, "command": line, "opened": opened,
        }));
        let answer = self.answers.recv().await.ok_or("The sign-in ended.")?;
        let _ = answer.taken.send(Ok(()));
        Ok(())
    }
}

/// A command as somebody would type it.
fn written(command: &Command) -> String {
    let command = command.as_std();
    let words = std::iter::once(command.get_program()).chain(command.get_args());
    let words: Vec<String> = words
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if cfg!(windows) {
        let quoted = words.iter().map(|word| match word.contains(' ') {
            true => format!("\"{word}\""),
            false => word.clone(),
        });
        quoted.collect::<Vec<_>>().join(" ")
    } else {
        shell_words::join(words)
    }
}

/// Opens the terminal of the computer with a command in it. A test never opens one.
fn open_window(line: &str, folder: &std::path::Path) -> bool {
    if cfg!(test) {
        return false;
    }
    let mut opener = if cfg!(windows) {
        let mut opener = std::process::Command::new("cmd.exe");
        opener.args(["/C", "start", "cmd.exe", "/K", line]);
        opener
    } else {
        let script = folder.join("Sign in.command");
        let text = format!("#!/bin/sh\nclear\n{line}\necho\necho 'You can close this window.'\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o700);
            if std::fs::write(&script, text).is_err()
                || std::fs::set_permissions(&script, mode).is_err()
            {
                return false;
            }
        }
        #[cfg(not(unix))]
        let _ = text;
        let mut opener = if cfg!(target_os = "macos") {
            std::process::Command::new("/usr/bin/open")
        } else {
            let mut opener = std::process::Command::new("x-terminal-emulator");
            opener.arg("-e");
            opener
        };
        opener.arg(script);
        opener
    };
    opener.spawn().is_ok()
}

/// What a command said so far that a person needs.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spoken {
    page: Option<String>,
    code: Option<String>,
    wants_code: bool,
}

impl Spoken {
    fn read(text: &str) -> Self {
        static MARKS: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(
                "\u{1b}(?:\\][^\u{7}\u{1b}]*(?:\u{7}|\u{1b}\\\\)|\\[[0-9;?]*[ -/]*[@-~]|[()][A-Z0-9]|[=>])",
            )
            .expect("a valid expression")
        });
        static CODE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"\b[A-Z0-9]{4}-[A-Z0-9]{4}\b").expect("a valid expression")
        });
        let plain = MARKS.replace_all(text, " ");
        let pages = plain.match_indices("https://").filter_map(|(at, _)| {
            let word = plain[at..].split(char::is_whitespace).next()?;
            // The end of the word may still be on its way.
            let whole = at + word.len() < plain.len();
            let word = word.trim_end_matches(|letter| ".,;:!?)>]\"'│|".contains(letter));
            (whole && word.parse::<axum::http::Uri>().is_ok()).then(|| word.to_owned())
        });
        let pages: Vec<String> = pages.collect();
        let signs = [
            "auth", "login", "device", "activate", "signin", "sign-in", "verif", "code=",
        ];
        let fits = |page: &&String| signs.iter().any(|sign| page.to_lowercase().contains(sign));
        let page = pages.iter().rfind(fits).cloned();
        let lower = plain.to_lowercase();
        let wants = [
            "paste",
            "enter the code",
            "enter code",
            "authorization code",
        ];
        let code = CODE.find(&plain).filter(|_| page.is_some());
        Self {
            code: code.map(|code| code.as_str().to_owned()),
            wants_code: page.is_some() && wants.iter().any(|words| lower.contains(words)),
            page,
        }
    }
}

/// A program in a terminal without a window. It ends with this value.
struct Hidden {
    heard: mpsc::UnboundedReceiver<String>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    done: Option<tokio::task::JoinHandle<bool>>,
    /// The terminal lives as long as this.
    _pty: Box<dyn portable_pty::MasterPty + Send>,
}

impl Hidden {
    fn start(command: &Command) -> Option<Self> {
        let command = command.as_std();
        let mut builder = CommandBuilder::new(command.get_program());
        builder.args(command.get_args());
        builder.env("TERM", "xterm-256color");
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => builder.env(name, value),
                None => builder.env_remove(name),
            }
        }
        if let Some(folder) = command.get_current_dir() {
            builder.cwd(folder);
        }
        // So wide that no address is cut into lines.
        let size = PtySize {
            rows: 60,
            cols: 4000,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pty = native_pty_system().openpty(size).ok()?;
        let mut child = pty.slave.spawn_command(builder).ok()?;
        drop(pty.slave);
        let mut reader = pty.master.try_clone_reader().ok()?;
        let (tell, heard) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count) = reader.read(&mut buffer) {
                let text = String::from_utf8_lossy(&buffer[..count]).into_owned();
                if count == 0 || tell.send(text).is_err() {
                    break;
                }
            }
        });
        Some(Hidden {
            heard,
            writer: pty.master.take_writer().ok()?,
            killer: child.clone_killer(),
            done: Some(tokio::task::spawn_blocking(move || {
                child.wait().is_ok_and(|status| status.success())
            })),
            _pty: pty.master,
        })
    }

    fn write(&mut self, text: &str) {
        let _ = self.writer.write_all(text.as_bytes());
        let _ = self.writer.flush();
    }

    /// Whether the program ended well.
    async fn ended(&mut self) -> bool {
        match self.done.take() {
            Some(done) => done.await.unwrap_or(false),
            None => false,
        }
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = self.killer.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_page_and_the_code() {
        let said = Spoken::read(
            "Docs: https://example.com/docs\r\n\u{1b}[1mOpen\u{1b}[0m https://github.com/login/device and enter WXYZ-1234.\r\n",
        );
        assert_eq!(
            said.page.as_deref(),
            Some("https://github.com/login/device")
        );
        assert_eq!(said.code.as_deref(), Some("WXYZ-1234"));
        let part = Spoken::read("Go to https://accounts.example.com/o/oauth2/auth?client");
        assert_eq!(part.page, None, "the rest is not there yet");
        let paste =
            Spoken::read("https://a.example.com/oauth?x=1 \nPaste the authorization code here: ");
        assert!(paste.wants_code && paste.code.is_none());
        assert_eq!(Spoken::read("What kind of agent? > One  Two").page, None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_hidden_program_shows_what_it_says_and_gets_an_answer() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "echo 'Open https://example.com/login now'; read code; test \"$code\" = right",
        ]);
        let mut hidden = Hidden::start(&command).unwrap();
        let mut said = String::new();
        while Spoken::read(&said).page.is_none() {
            said += &hidden.heard.recv().await.unwrap();
        }
        hidden.write("right\r");
        assert!(hidden.ended().await);
        assert_eq!(written(&command).lines().count(), 1);
    }
}
