//! The Rust server, started as a program of its own beside this one. It stops when its input is
//! closed, so it also stops when this program is ended the hard way.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Long, because a big database is brought up to date before the server listens.
const START_WAIT: Duration = Duration::from_secs(60);
const STOP_WAIT: Duration = Duration::from_secs(10);

pub struct Server {
    child: Child,
    /// Signs one new window in. It works once, for five minutes.
    pub pairing_url: String,
}

pub fn start(data_dir: &Path, port: u16) -> Result<Server, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = program.parent().ok_or("This program has no folder.")?;
    let name = format!("slop-factory-server{}", std::env::consts::EXE_SUFFIX);
    let (server, web) = (folder.join(name), folder.join("web"));
    for needed in [&server, &web.join("index.html")] {
        if !needed.is_file() {
            return Err(format!("{} is missing.", needed.display()));
        }
    }
    std::fs::create_dir_all(data_dir)
        .map_err(|error| format!("{} cannot be made: {error}", data_dir.display()))?;
    // Only faults of the last start. The server writes no messages or secrets there.
    let faults = std::fs::File::create(data_dir.join("server-errors.log"))
        .map_err(|error| format!("{} cannot be written: {error}", data_dir.display()))?;
    let mut command = Command::new(&server);
    command
        .arg("--data-dir")
        .arg(data_dir.join("userdata"))
        .args(["--port", &port.to_string(), "--stop-with-input", "yes"])
        .arg("--web-dir")
        .arg(&web)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(faults);
    if let Some(home) = std::env::home_dir() {
        command.current_dir(home);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("The server could not start: {error}"))?;
    let output = child.stdout.take().ok_or("The server has no output.")?;
    let (tell, ready) = mpsc::channel();
    // It keeps reading after the start, so that the server can always write.
    std::thread::spawn(move || {
        let mut pairing = None;
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(url) = line.strip_prefix("pairingUrl: ") {
                pairing = Some(url.to_owned());
            } else if line.starts_with("Listening on ") {
                let _ = tell.send(pairing.take());
            }
        }
    });
    match ready.recv_timeout(START_WAIT) {
        Ok(Some(pairing_url)) => Ok(Server { child, pairing_url }),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            let reason = std::fs::read_to_string(data_dir.join("server-errors.log"));
            let reason = reason.unwrap_or_default();
            Err(format!("The server did not start.\n\n{}", reason.trim()))
        }
    }
}

impl Server {
    pub fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Lets it end its agents and terminals, and ends it when that takes too long.
    pub fn stop(&mut self) {
        drop(self.child.stdin.take());
        let end = Instant::now() + STOP_WAIT;
        while !self.has_ended() {
            if Instant::now() > end {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Whether this cookie still signs in. `cookie` is `name=value`.
pub fn knows(port: u16, cookie: &str) -> bool {
    let ask = || -> std::io::Result<String> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(
            stream,
            "GET /api/auth/session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        )?;
        let mut answer = String::new();
        stream.take(64 * 1024).read_to_string(&mut answer)?;
        Ok(answer)
    };
    let answer = ask().unwrap_or_default();
    let body = answer.split_once("\r\n\r\n").map(|(_, body)| body);
    body.and_then(|body| serde_json::from_str::<serde_json::Value>(body).ok())
        .is_some_and(|state| state["authenticated"] == true)
}
