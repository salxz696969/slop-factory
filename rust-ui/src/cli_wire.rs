//! A local, same-user connection between slop and the running desktop app.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const WAIT: Duration = Duration::from_secs(30);
const LIMIT: u64 = 96 << 20;

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    State,
    Windows,
    Window { command: String },
    NewWindow,
    Commands,
    Run { command: String },
    Look { part: Option<String>, value: Option<String> },
    Agents { install: Option<String> },
    OpenProject { path: String },
    OpenThread { id: String },
    SplitThread { id: String, side: String },
    PanelThread { id: String },
    OpenFile { path: String },
    OpenPage { url: String },
    Rpc { method: String, payload: Value, first: bool },
    Screen,
    Input { input: Input },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Input {
    Move { x: f32, y: f32 },
    Click { x: f32, y: f32, button: Option<String> },
    Button { x: f32, y: f32, button: String, down: bool },
    Scroll { x: f32, y: f32, dx: f32, dy: f32 },
    Key { chord: String },
    Text { text: String },
}

pub type Reply = Result<Value, String>;

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub proof: [u8; 32],
    pub window: u64,
    pub action: Action,
}

#[derive(Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    proof: Vec<u8>,
}

pub fn state_dir() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".slop-factory-rust-full").join("window"))
}

fn endpoint(folder: &Path) -> PathBuf {
    folder.join("slop-cli.json")
}

fn failure(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn read<T: serde::de::DeserializeOwned>(stream: &TcpStream) -> io::Result<T> {
    let mut bytes = Vec::new();
    BufReader::new(stream).take(LIMIT + 1).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 > LIMIT || bytes.last() != Some(&b'\n') {
        return Err(failure("Invalid or oversized CLI message"));
    }
    serde_json::from_slice(&bytes).map_err(failure)
}

pub fn send(mut stream: &TcpStream, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut stream, value).map_err(failure)?;
    stream.write_all(b"\n")
}

pub fn connect(folder: &Path, window: u64, action: Action) -> Reply {
    let descriptor = std::fs::read(endpoint(folder)).map_err(|_| "Start Slop Factory before running this command.")?;
    let Endpoint { port, proof } =
        serde_json::from_slice(&descriptor).map_err(|_| "Invalid Slop Factory CLI endpoint.")?;
    #[cfg(windows)]
    let proof = windows_dpapi::decrypt_data(&proof, windows_dpapi::Scope::User, None)
        .map_err(|_| "The CLI endpoint belongs to another Windows user.")?;
    let proof = proof.try_into().map_err(|_| "Invalid Slop Factory CLI credential.")?;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into();
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .map_err(|_| "Could not connect to the running Slop Factory app.")?;
    stream.set_read_timeout(Some(WAIT + Duration::from_secs(2))).map_err(|error| error.to_string())?;
    stream.set_write_timeout(Some(Duration::from_secs(3))).map_err(|error| error.to_string())?;
    send(&stream, &Request { proof, window, action }).map_err(|error| error.to_string())?;
    read(&stream).map_err(|error| error.to_string())?
}

pub fn publish(folder: &Path, port: u16, proof: [u8; 32]) -> io::Result<()> {
    #[cfg(windows)]
    let proof = windows_dpapi::encrypt_data(&proof, windows_dpapi::Scope::User, None).map_err(failure)?;
    #[cfg(not(windows))]
    let proof = proof.to_vec();
    std::fs::create_dir_all(folder)?;
    let temp = folder.join(format!("slop-cli-{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = serde_json::to_writer(&mut file, &Endpoint { port, proof }).map_err(failure);
    drop(file);
    let result = result.and_then(|()| std::fs::rename(&temp, endpoint(folder)));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}
