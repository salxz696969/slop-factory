//! A newer release of this program: finding it on GitHub, downloading it and changing to it.
//!
//! Windows does not let a program that runs be written over, but it may get another name. So the windows close as
//! always, which ends the agents and writes everything down. Then this program, without a window, puts the new one
//! in its place, starts it and waits until it is connected. If that does not happen, the old one opens again.
//!
//! On a Mac the program is the whole folder `Slop Factory.app`, and a release has it packed.

use crate::app::App;
use crate::clock;
use crate::composer::{button, take_shortcut};
use crate::model::Status;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Color32, Key, Modifiers, Rect, Sense, Ui, ViewportCommand, ViewportId, pos2, vec2};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The number of this release, which `build.rs` names.
pub const RELEASE: &str = env!("SLOP_FACTORY_RELEASE");

const LIST: &str = "https://api.github.com/repos/salxz696969/slop-factory/releases?per_page=20";
/// Served from `github.com`, so checking for updates does not use the 60/hour unauthenticated API quota.
const LATEST: &str = if cfg!(target_os = "macos") {
    "https://github.com/salxz696969/slop-factory/releases/latest/download/VERSION-mac.txt"
} else if cfg!(target_os = "linux") {
    "https://github.com/salxz696969/slop-factory/releases/latest/download/VERSION-linux.txt"
} else {
    "https://github.com/salxz696969/slop-factory/releases/latest/download/VERSION.txt"
};
/// The program for this computer among the files of a release.
const FILE: &str = if cfg!(target_os = "macos") {
    "slop-factory-mac.zip"
} else if cfg!(target_os = "linux") {
    "slop-factory-linux-x86_64"
} else {
    "slop-factory.exe"
};
/// Only files from here are started.
const FILES: &str = "https://github.com/salxz696969/slop-factory/releases/download/";
/// Names another list, to try an update before there is a release.
const TRIAL: &str = "SLOP_FACTORY_RELEASES";
const CHECK_NOTICE_MS: i64 = 8_000;

/// The names beside the program: what was downloaded, and the version before this one.
pub const NEXT: &str = "slop-factory.download";
pub const BEFORE: &str = if cfg!(windows) { "slop-factory-before.exe" } else { "slop-factory-before" };
/// The same on a Mac, in a hidden folder beside the app, so that nobody sees the app twice.
#[cfg(target_os = "macos")]
const BESIDE: &str = ".slop-factory-update";
/// A file in the folder of the window while a program that was just started has not connected yet.
const NOTE: &str = "updating";

/// GitHub answers 60 times an hour to an address without an account, and this leaves room for others.
const EVERY: i64 = 5 * 60_000;
const AFTER_FAILURE: i64 = 10 * 60_000;
/// So long no thread may work, because one that ends can start the next.
const CALM: i64 = 3_000;
const LONGEST_LOOK: Duration = Duration::from_secs(30);
const LONGEST_LOAD: Duration = Duration::from_secs(30 * 60);
const LONGEST_START: Duration = Duration::from_secs(90);

/// Set when the windows close for an update, and read once they are gone.
static CHANGES: Mutex<bool> = Mutex::new(false);

/// The number of a release, such as 4.0. After 4.9 comes 4.10.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Number(u32, u32);

impl Number {
    fn read(text: &str) -> Option<Self> {
        let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
        Some(Number(whole.parse().ok()?, part.parse().ok()?))
    }
}

impl fmt::Display for Number {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "{}.{}", self.0, self.1)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Offer {
    number: Number,
    address: String,
    sha: String,
    size: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Rest,
    /// So many bytes are here.
    Loading(u64),
    Ready,
}

#[derive(Clone, Default)]
struct State {
    /// The server runs in this program, so it can be changed.
    able: bool,
    offer: Option<Offer>,
    stage: Stage,
    /// The person wants the update, and does not only look at it.
    wanted: bool,
    /// Threads that work are stopped for it.
    force: bool,
    closing: bool,
    /// The person clicked on the button in the thread list, and nothing else has to be asked.
    quick: bool,
    looking: bool,
    /// When to look again.
    next_look: i64,
    said: Option<String>,
    last_restart: Option<String>,
}

/// What all windows know of the update, and whether this one shows it.
#[derive(Default)]
pub struct Updates {
    shared: Arc<Mutex<State>>,
    pub open: bool,
    check_notice: Option<(String, i64)>,
    /// Since when no thread works.
    calm: Option<i64>,
    told: bool,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Updates {
    /// The same for another window.
    pub fn share(&self) -> Self {
        Updates { shared: self.shared.clone(), ..Updates::default() }
    }

    /// All windows close now, and none takes the place of the first one.
    pub fn is_closing(&self) -> bool {
        lock(&self.shared).closing
    }

    /// A newer version is there.
    pub fn has_offer(&self) -> bool {
        lock(&self.shared).offer.is_some()
    }

    pub fn is_able(&self) -> bool {
        lock(&self.shared).able
    }

    pub fn provide_update(&self, ctx: egui::Context) {
        let updates = self.share();
        slop_factory_server::provide_update(move |start| {
            let status = updates.remote(start);
            if start {
                ctx.request_repaint_of(ViewportId::ROOT);
            }
            status
        });
    }

    fn remote(&self, start: bool) -> Value {
        let mut state = lock(&self.shared);
        if start && state.able && !state.wanted && !state.quick && !state.closing {
            (state.quick, state.said, state.last_restart) = (true, None, None);
        }
        let busy = state.quick || state.wanted || state.closing;
        let message = match state.stage {
            _ if state.closing => "Restarting…",
            Stage::Loading(_) if state.wanted => "Downloading the update…",
            Stage::Ready if state.wanted => "Downloaded. Waiting for the desktop to be idle…",
            _ if state.quick => "Checking for updates…",
            _ => state.said.as_deref().or(state.last_restart.as_deref()).unwrap_or_default(),
        };
        // The phone draws a bar from these. `received` moves only while the file is coming in.
        let stage = if state.closing {
            "restarting"
        } else {
            match state.stage {
                Stage::Loading(_) => "loading",
                Stage::Ready => "ready",
                Stage::Rest => "rest",
            }
        };
        let received = match state.stage {
            Stage::Loading(done) => Some(done),
            _ => None,
        };
        serde_json::json!({
            "available": state.able, "version": RELEASE, "busy": busy, "message": message,
            "target": state.offer.as_ref().map(|offer| offer.number.to_string()),
            "stage": stage,
            "received": received,
            "size": state.offer.as_ref().map(|offer| offer.size),
        })
    }

    fn state(&self) -> State {
        lock(&self.shared).clone()
    }
}

/// Whether this program came from a release. One that somebody built themselves must not be replaced by a release.
fn is_published() -> bool {
    env!("SLOP_FACTORY_PUBLISHED") == "true"
}

fn can_update() -> bool {
    let released = is_published()
        && cfg!(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))
        && cfg!(not(debug_assertions));
    released && place().is_ok() || std::env::var_os(TRIAL).is_some()
}

/// Where the program is, where a new one waits, and where the one before it goes. All in one folder of the disk,
/// so that each only gets another name.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    own: PathBuf,
    next: PathBuf,
    before: PathBuf,
}

impl Place {
    #[cfg(any(not(target_os = "macos"), test))]
    fn beside(own: PathBuf) -> Self {
        Place { next: own.with_file_name(NEXT), before: own.with_file_name(BEFORE), own }
    }

    /// The app around the program that runs in it.
    #[cfg(target_os = "macos")]
    fn around(program: &Path) -> Result<Self, String> {
        let app = program.ancestors().nth(3).filter(|app| app.extension().is_some_and(|end| end == "app"));
        let app = app.ok_or("Only the app can update itself.")?;
        let beside = app.with_file_name(BESIDE);
        Ok(Place { own: app.to_owned(), next: beside.join("next.app"), before: beside.join("before.app") })
    }
}

fn place() -> Result<Place, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    return Place::around(&program);
    #[cfg(not(target_os = "macos"))]
    Ok(Place::beside(program))
}

/// What is started of a program: on a Mac the file in the app.
fn file_in(program: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { program.join("Contents/MacOS/slop-factory") } else { program.to_owned() }
}

/// Downloads the new program to where it waits.
fn fetch(offer: &Offer, place: &Place, tell: impl Fn(u64)) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        return fetch_app(offer, place, tell);
    }
    load(offer, &place.next, tell)?;
    let_run(&place.next).map_err(|error| format!("The new version could not be saved: {error}"))
}

/// On Linux a file is a program only when it is marked as one.
pub fn let_run(_file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::set_permissions(_file, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    Ok(())
}

/// Downloads the packed app and unpacks it. An app that was opened where it was downloaded runs from a place that
/// cannot be written.
fn fetch_app(offer: &Offer, place: &Place, tell: impl Fn(u64)) -> Result<(), String> {
    let beside = place.next.parent().ok_or("The app has no folder around it.")?;
    fs::create_dir_all(beside).map_err(|_| "Move Slop Factory to the Applications folder, so that it can update.")?;
    let (packed, fresh) = (beside.join("next.zip"), beside.join("new"));
    load(offer, &packed, tell)?;
    let unpacked = unpack(&packed, &fresh, &place.next);
    let _ = (fs::remove_file(&packed), fs::remove_dir_all(&fresh));
    unpacked.map_err(|error| format!("The new version could not be unpacked: {error}"))
}

fn unpack(packed: &Path, fresh: &Path, next: &Path) -> io::Result<()> {
    let done = |command: &mut Command| match command.output()? {
        output if output.status.success() => Ok(()),
        output => Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim().to_owned())),
    };
    remove(fresh)?;
    done(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(packed).arg(fresh))?;
    let app = fresh.join("Slop Factory.app");
    done(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&app))?;
    remove(next)?;
    fs::rename(app, next)
}

/// Removes a program that may not be there.
fn remove(program: &Path) -> io::Result<()> {
    let removed = if program.is_dir() { fs::remove_dir_all(program) } else { fs::remove_file(program) };
    removed.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

fn agent(limit: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(10)));
    config.timeout_global(Some(limit)).max_idle_connections(0).build().into()
}

/// The newest release after this number that has a program with a known hash.
fn newest(list: &Value, own: Number, files: &str) -> Option<Offer> {
    let offer = |release: &Value| {
        let number = Number::read(release["tag_name"].as_str()?.strip_prefix("rust-v")?)?;
        let file = release["assets"].as_array()?.iter().find(|file| file["name"] == FILE)?;
        let address = file["browser_download_url"].as_str()?.to_owned();
        let sha = file["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        let fits = number > own && address.starts_with(files) && sha.len() == 64;
        fits.then_some(Offer { number, address, sha, size: file["size"].as_u64()? })
    };
    let releases = list.as_array()?.iter().filter(|it| it["draft"] != true && it["prerelease"] != true);
    releases.filter_map(offer).max_by_key(|offer| offer.number)
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash_of(file: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(file)?, &mut hash)?;
    Ok(hex(hash))
}

/// Reads the newest version and SHA-256 from `VERSION.txt`, or the one for a Mac or Linux.
fn parse_version_note(text: &str) -> Option<(Number, String)> {
    let number = text.lines().find_map(|line| {
        let rest = line.strip_prefix(FILE)?;
        let (_, version) = rest.split_once(", version ")?;
        Number::read(version.trim())
    })?;
    let sha = text.lines().find_map(|line| line.strip_prefix("SHA-256:"))?.trim().to_lowercase();
    let valid_sha = sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit());
    valid_sha.then_some((number, sha))
}

fn look_latest(latest: &str, files: &str, own: Number) -> Result<Option<Offer>, String> {
    let agent = agent(LONGEST_LOOK);
    let answer = agent.get(latest).header("User-Agent", "Slop-Factory").call();
    let text = answer.and_then(|mut answer| answer.body_mut().with_config().limit(64 << 10).read_to_string());
    let text = text.map_err(|error| format!("GitHub did not answer: {error}"))?;
    let (number, sha) = parse_version_note(&text).ok_or_else(|| "The latest release could not be read.".to_owned())?;
    if number <= own {
        return Ok(None);
    }
    let address = format!("{files}rust-v{number}/{FILE}");
    if !address.starts_with(files) {
        return Ok(None);
    }
    let head = agent.head(&address).header("User-Agent", "Slop-Factory").call();
    let head = head.map_err(|error| format!("GitHub did not answer: {error}"))?;
    let size = head
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|size| *size > 0)
        .ok_or_else(|| "The size of the release could not be read.".to_owned())?;
    Ok(Some(Offer { number, address, sha, size }))
}

fn look_list(list: &str, files: &str, own: Number) -> Result<Option<Offer>, String> {
    let answer = agent(LONGEST_LOOK).get(list).header("User-Agent", "Slop-Factory").call();
    let text = answer.and_then(|mut answer| answer.body_mut().with_config().limit(4 << 20).read_to_string());
    let text = text.map_err(|error| format!("GitHub did not answer: {error}"))?;
    let list: Value = serde_json::from_str(&text).map_err(|_| "The list of releases could not be read.")?;
    Ok(newest(&list, own, files))
}

fn look() -> Result<Option<Offer>, String> {
    let own = Number::read(RELEASE).unwrap_or(Number(u32::MAX, 0));
    let offer = match std::env::var(TRIAL).ok() {
        Some(list) => look_list(&list, "", own)?,
        None => match look_latest(LATEST, FILES, own) {
            Ok(offer) => offer,
            Err(_) => look_list(LIST, FILES, own)?,
        },
    };
    let Some(offer) = offer else { return Ok(None) };
    // Without a new number in `build.rs` the newest program would offer itself again and again.
    let own = std::env::current_exe().and_then(|own| hash_of(&own));
    Ok(Some(offer).filter(|offer| own.is_ok_and(|own| own != offer.sha)))
}

/// Downloads the program. What is not exactly the file of the release does not stay.
fn load(offer: &Offer, to: &Path, tell: impl Fn(u64)) -> Result<(), String> {
    let unsaved = |error: io::Error| format!("The new version could not be saved: {error}");
    let answer = agent(LONGEST_LOAD).get(&offer.address).call();
    let mut answer = answer.map_err(|error| format!("The download did not begin: {error}"))?;
    let mut from = answer.body_mut().as_reader();
    let mut file = File::create(to).map_err(unsaved)?;
    let (mut hash, mut done, mut part) = (Sha256::new(), 0, vec![0; 1 << 16]);
    while done <= offer.size {
        let count = from.read(&mut part).map_err(|error| format!("The download stopped: {error}"))?;
        if count == 0 {
            break;
        }
        done += count as u64;
        hash.update(&part[..count]);
        file.write_all(&part[..count]).map_err(unsaved)?;
        tell(done);
    }
    file.sync_all().map_err(unsaved)?;
    drop(file);
    if done == offer.size && hex(hash) == offer.sha {
        return Ok(());
    }
    let _ = fs::remove_file(to);
    Err("What arrived is not the file of the release, so it was deleted. Try it again.".into())
}

/// A scanner for viruses can hold a file for a moment.
fn patiently(mut run: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..20 {
        if run().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    run()
}

/// Keeps the threads as they are before the new version sees them, in the place of the copy of the last update.
fn back_up(data: &Path) -> io::Result<()> {
    let above = data.parent().ok_or_else(|| io::Error::other("the data has no folder around it"))?;
    let (fresh, kept) = (above.join("before-update.new"), above.join("before-update"));
    let _ = fs::remove_dir_all(&fresh);
    fs::create_dir_all(&fresh)?;
    for name in ["statev2.sqlite", "statev2.sqlite-wal", "statev2.sqlite-shm", "settings.json"] {
        if data.join(name).exists() {
            fs::copy(data.join(name), fresh.join(name))?;
        }
    }
    if kept.exists() {
        patiently(|| fs::remove_dir_all(&kept))?;
    }
    patiently(|| fs::rename(&fresh, &kept))
}

/// Waits until the program that was started takes the note away. One that ends well was closed by the person.
fn comes_up(child: &mut Child, note: &Path, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while note.exists() {
        if let Ok(Some(status)) = child.try_wait() {
            return status.success();
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

/// Puts the new program in the place of this one and starts it. When this fails, the old one is in its place again.
fn change(place: &Place, note: &Path, limit: Duration, start: impl Fn(&Path) -> io::Result<Child>) -> io::Result<()> {
    let Place { own, next, before } = place;
    patiently(|| remove(before))?;
    patiently(|| fs::rename(own, before))?;
    let started = patiently(|| fs::rename(next, own)).and_then(|()| fs::write(note, "new")).and_then(|()| start(own));
    let problem = match started {
        Ok(mut child) => {
            if comes_up(&mut child, note, limit) {
                return Ok(());
            }
            io::Error::other("The new version did not open.")
        }
        Err(error) => error,
    };
    patiently(|| remove(own))?;
    patiently(|| fs::rename(before, own))?;
    Err(problem)
}

/// Changes the program, if the windows were closed for that. The windows and the server must be gone.
pub fn finish(data: &Path, state: &Path) {
    if !std::mem::take(&mut *lock(&CHANGES)) {
        return;
    }
    let Ok(place) = place() else { return };
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let start = |program: &Path| Command::new(file_in(program)).args(&arguments).spawn();
    let note = state.join(NOTE);
    if let Err(problem) = back_up(data).and_then(|()| change(&place, &note, LONGEST_START, start)) {
        let _ = fs::write(&note, format!("old\n{problem}"));
        let _ = start(&place.own).or_else(|_| start(&place.before));
    }
}

/// How the update went, once after it. Taking the note away tells the program before this one that it can end.
fn outcome(state: &Path) -> Option<String> {
    let text = fs::read_to_string(state.join(NOTE)).ok()?;
    let _ = fs::remove_file(state.join(NOTE));
    Some(match text.strip_prefix("old") {
        Some(problem) => {
            format!("The update did not work, so this is the version from before. {}", problem.trim())
        }
        None => format!("Slop Factory was updated to version {RELEASE}."),
    })
}

fn threads(count: usize) -> String {
    if count == 1 { "1 thread is working".to_owned() } else { format!("{count} threads are working") }
}

impl App {
    pub fn update_check_notice(&self) -> Option<(&str, i64)> {
        let (words, until) = self.update.check_notice.as_ref()?;
        let left = *until - self.now;
        if left <= 0 {
            return None;
        }
        self.ctx.request_repaint_after(Duration::from_millis(left as u64));
        Some((words, *until - CHECK_NOTICE_MS))
    }

    /// The threads that closing the program would cut off.
    fn working_threads(&self) -> usize {
        let threads = self.shell.threads.values().filter(|thread| thread.deleted_at.is_none());
        let threads = threads.filter(|it| it.lineage.relationship_to_parent.as_deref() != Some("subagent"));
        threads.filter(|thread| thread.is_running() || thread.status() == Status::Waiting).count()
    }

    /// Looks for a release now and then, and closes all windows once one is there and wanted. Only for the first
    /// window, also while it is minimized.
    pub fn follow_update(&mut self) {
        if self.inside.is_none() || !self.connected {
            return;
        }
        if !std::mem::replace(&mut self.update.told, true)
            && let Some(words) = outcome(&self.stored.folder)
        {
            lock(&self.update.shared).last_restart = Some(words.clone());
            self.say(words);
        }
        if !can_update() {
            return;
        }
        let now = clock::now();
        let state = self.update.state();
        if !state.able {
            lock(&self.update.shared).able = true;
        }
        if now >= state.next_look && !state.looking {
            self.look_for_update(false);
        }
        self.follow_quick();
        if state.closing {
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            return;
        }
        if state.stage != Stage::Ready || !state.wanted {
            self.update.calm = None;
            return;
        }
        if self.is_time_to_update(now, state.force) {
            lock(&self.update.shared).closing = true;
            *lock(&CHANGES) = true;
            self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        self.ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn is_time_to_update(&mut self, now: i64, force: bool) -> bool {
        if !self.shell.loaded || self.working_threads() > 0 {
            self.update.calm = None;
            return force;
        }
        let since = *self.update.calm.get_or_insert(now);
        force || now - since >= CALM
    }

    /// `asked` when the person wants to know, so that they hear also that there is nothing.
    fn look_for_update(&self, asked: bool) {
        let (shared, ctx) = (self.update.shared.clone(), self.ctx.clone());
        {
            let mut state = lock(&shared);
            (state.looking, state.next_look) = (true, clock::now() + EVERY);
            if asked {
                state.said = None;
            }
        }
        std::thread::spawn(move || {
            let found = look();
            let mut state = lock(&shared);
            state.looking = false;
            let words = match found {
                Ok(offer) => {
                    let words = offer.is_none().then(|| "This is the newest version.".to_owned());
                    if state.stage == Stage::Rest {
                        state.offer = offer;
                    }
                    words
                }
                Err(problem) => {
                    state.next_look = clock::now() + AFTER_FAILURE;
                    Some(problem)
                }
            };
            if asked {
                state.said = words;
            }
            drop(state);
            ctx.request_repaint_of(ViewportId::ROOT);
        });
    }

    fn begin_update(&self, force: bool) {
        let (shared, ctx) = (self.update.shared.clone(), self.ctx.clone());
        let mut state = lock(&shared);
        let Some(offer) = state.offer.clone() else { return };
        (state.wanted, state.force, state.said) = (true, force, None);
        let loads = state.stage == Stage::Rest;
        if loads {
            state.stage = Stage::Loading(0);
        }
        drop(state);
        ctx.request_repaint_of(ViewportId::ROOT);
        if !loads {
            return;
        }
        std::thread::spawn(move || {
            let tell = |done| lock(&shared).stage = Stage::Loading(done);
            let loaded = place().and_then(|place| fetch(&offer, &place, tell));
            let mut state = lock(&shared);
            match loaded {
                Ok(()) => state.stage = Stage::Ready,
                Err(problem) => (state.stage, state.wanted, state.said) = (Stage::Rest, false, Some(problem)),
            }
            drop(state);
            ctx.request_repaint_of(ViewportId::ROOT);
        });
    }

    /// The sidebar button and its shortcut share the same check, download and restart flow.
    pub fn open_update(&mut self) {
        self.update.check_notice = None;
        if self.update.state().wanted {
            self.update.open = true;
            return;
        }
        {
            let mut state = lock(&self.update.shared);
            (state.quick, state.said) = (true, None);
        }
        self.follow_quick();
    }

    /// Goes on with that click once GitHub answered, and says when there is nothing or it did not work.
    fn follow_quick(&mut self) {
        let state = self.update.state();
        if !state.quick || state.looking || state.wanted {
            return;
        }
        if let Some(said) = state.said {
            lock(&self.update.shared).quick = false;
            self.update.check_notice = Some((said, self.now + CHECK_NOTICE_MS));
        } else if state.offer.is_some() {
            self.begin_update(false);
            // Then the person can choose not to wait.
            self.update.open |= self.working_threads() > 0;
        } else {
            self.look_for_update(true);
        }
    }

    /// The button at the foot of the thread list: a quiet arrow, on a key once there is a new version. The words are in its tip.
    pub fn update_button(&mut self, ui: &Ui, left: f32, top: f32) {
        let state = self.update.state();
        if !state.able {
            return;
        }
        if state.wanted || state.quick {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        let rect = crate::bar::square(left, top, 28.0);
        let response = ui.interact(rect, ui.scope_id().with("update"), Sense::click());
        let (fill, color) = match (state.offer.is_some(), response.hovered()) {
            // The arrow stays white on the blue key, the same as the send button.
            (true, _) => (theme::primary(), Color32::WHITE),
            (false, true) => (theme::hover(), theme::text()),
            (false, false) => (Color32::TRANSPARENT, theme::muted()),
        };
        if state.offer.is_some() {
            crate::key::key(ui, &response, rect, 9.0, fill);
        } else {
            theme::fill(ui.painter(), rect, 8.0, fill);
        }
        let looks = state.quick && state.looking;
        let about = match (&state.offer, state.stage) {
            _ if looks => "Looking for a new version…".to_owned(),
            (Some(offer), Stage::Loading(done)) if state.wanted => {
                format!("Downloading Slop Factory {}: {}%", offer.number, done * 100 / offer.size.max(1))
            }
            (Some(offer), _) if state.wanted => format!("Slop Factory {} opens once no thread works", offer.number),
            (Some(offer), _) => format!("Update to Slop Factory {}", offer.number),
            (None, _) => format!("Look for an update. This is version {RELEASE}"),
        };
        match (&state.offer, state.stage) {
            (Some(offer), Stage::Loading(done)) if state.wanted => {
                let share = done as f32 / offer.size.max(1) as f32 * 100.0;
                crate::limits::ring_in(ui.painter(), rect.center(), share, Color32::WHITE);
            }
            _ if looks => icons::REFRESH_CW.draw(ui.painter(), rect.center(), 16.0, color),
            _ => icons::DOWNLOAD.draw(ui.painter(), rect.center(), 16.0, color),
        }
        crate::keyboard::ring(ui.painter(), &response, 8.0);
        let (enabled, name) = (ui.is_enabled(), about.clone());
        response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if !self.is_side {
            self.peek.record(rect, "update.open");
        }
        if response.clicked() {
            self.open_update();
        } else {
            response.hint(self.with_keys(&about, "update.open"));
        }
    }

    /// The card on the settings. Gives where it ends.
    pub fn update_line(&mut self, ui: &Ui, left: f32, width: f32, top: f32) -> f32 {
        let state = self.update.state();
        let painter = ui.painter();
        let place = Rect::from_min_size(pos2(left, top), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        sm(theme::text()).weight(500.0).label(ui, pos2(left + 17.0, top + 12.0), &format!("Slop Factory {RELEASE}"));
        let words = match (&state.offer, state.said) {
            _ if state.looking => "Looking for a new version…".to_owned(),
            (_, Some(said)) => said,
            (Some(offer), None) => format!("Version {} is out.", offer.number),
            (None, None) if !state.able => "Your own build. It does not update by itself.".to_owned(),
            (None, None) => "This is the version you have.".to_owned(),
        };
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(painter, &words, width - 130.0);
        let bottom = top + 48.0 + words.size().y;
        theme::label(ui, pos2(left + 17.0, top + 35.0), words, theme::muted());
        painter.set(frame, egui::epaint::RectShape::filled(place.with_max_y(bottom), 12.0, theme::popup_card()));
        let rect = Rect::from_min_size(pos2(left + width - 90.0, (top + bottom) / 2.0 - 14.0), vec2(74.0, 28.0));
        if !state.able {
            return bottom;
        }
        if state.offer.is_some() {
            if button(ui, rect, "Update", "update the app", true).clicked() {
                self.update.open = true;
            }
        } else if button(ui, rect, "Check", "look for a new version", false).clicked() && !state.looking {
            self.look_for_update(true);
        }
        bottom
    }

    /// Says what the update does, and how far it is.
    pub fn update_window(&mut self, ui: &mut Ui) {
        if !self.update.open {
            return;
        }
        let state = self.update.state();
        let Some(offer) = state.offer else {
            self.update.open = false;
            return;
        };
        let working = self.working_threads();
        let mut about = match state.stage {
            _ if state.closing => "Closing…".to_owned(),
            Stage::Loading(done) if state.wanted => {
                format!("Downloading: {} of {} MB.", done / 1_000_000, offer.size / 1_000_000)
            }
            Stage::Ready if state.wanted => "The new version is downloaded.".to_owned(),
            _ => "The app downloads the new version, closes, and opens again with the same windows. Your threads are \
                  backed up first. Terminals and what runs in them are closed."
                .to_owned(),
        };
        if working > 0 && !state.closing && !(state.wanted && state.force) {
            about += &format!("\n\n{}. ", threads(working));
            about += if state.wanted {
                "The app closes by itself once nothing works any more."
            } else {
                "If you update now, that work stops, and most of it goes on by itself in the new version."
            };
        }
        if let Some(said) = &state.said {
            about += &format!("\n\n{said}");
        }
        // From the right. The first one is blue.
        let buttons: &[&str] = match (state.wanted, working > 0) {
            _ if state.closing => &[],
            (false, false) => &["Update", "Later"],
            (false, true) => &["When they finish", "Update now", "Later"],
            (true, true) if !state.force => &["Hide", "Update now", "Stop"],
            (true, _) => &["Hide", "Stop"],
        };
        let mut pressed = None;
        if ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape)) {
            pressed = Some("Later");
        }
        crate::pages::to_front(ui.ctx(), "update");
        let modal = egui::Modal::new(egui::Id::unique("update")).frame(theme::frame(16));
        let wide = crate::room::width(ui.ctx(), 512.0);
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let painter = ui.painter().clone();
            let title = format!("Update to Slop Factory {}", offer.number);
            let title = sm(theme::text()).size(18.0, 26.0).weight(600.0).wrap(&painter, &title, wide - 48.0);
            let about = sm(theme::muted()).wrap(&painter, &about, wide - 48.0);
            let height = 24.0 + title.size().y + 8.0 + about.size().y + 24.0 + 32.0 + 20.0;
            let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
            let after = rect.top() + 32.0 + title.size().y;
            theme::label(ui, rect.min + vec2(24.0, 24.0), title, theme::text());
            theme::label(ui, pos2(rect.left() + 24.0, after), about, theme::muted());
            let mut right = rect.right() - 24.0;
            for (place, name) in buttons.iter().enumerate() {
                let words = sm(theme::text()).weight(500.0).lay(&painter, name, 200.0);
                let size = vec2(words.size().x + 24.0, 32.0);
                let place_of = Rect::from_min_size(pos2(right - size.x, rect.bottom() - 52.0), size);
                let response = button(ui, place_of, name, name, place == 0);
                if place == 0 {
                    crate::keyboard::begin_at(ui, &response);
                }
                if response.clicked() {
                    pressed = Some(*name);
                }
                right -= size.x + 8.0;
            }
        });
        // A newly opened sheet can otherwise sit above a previously shown update dialog.
        if self.sheet.is_some() {
            ui.ctx().move_to_top(shown.response.layer_id);
        }
        if pressed.is_none() && shown.backdrop_response.clicked() {
            pressed = Some("Later");
        }
        if state.wanted {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        match pressed {
            Some("Update" | "When they finish") => self.begin_update(false),
            Some("Update now") => self.begin_update(true),
            Some("Stop") => {
                let mut state = lock(&self.update.shared);
                (state.wanted, state.quick) = (false, false);
            }
            Some(_) => self.update.open = false,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("slop-factory-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_a_newer_release_of_this_program_is_offered() {
        let release = |tag: &str, address: &str| {
            json!({ "tag_name": tag, "draft": false, "prerelease": false, "assets": [{
                "name": FILE, "size": 5, "digest": format!("sha256:{}", "A".repeat(64)),
                "browser_download_url": format!("{address}{tag}/{FILE}"),
            }] })
        };
        let mut trial = release("rust-v12", FILES);
        trial["prerelease"] = true.into();
        let mut unknown = release("rust-v13", FILES);
        unknown["assets"][0]["digest"] = Value::Null;
        let list = json!([
            release("rust-v3", FILES),
            release("rust-v10", FILES),
            release("electron-v50", FILES),
            trial,
            unknown,
            release("rust-v11", "https://example.com/"),
        ]);
        let offer = newest(&list, Number(2, 0), FILES).unwrap();
        assert_eq!((offer.number, offer.size, offer.sha), (Number(10, 0), 5, "a".repeat(64)));
        assert_eq!(newest(&list, Number(10, 0), FILES), None);
        assert_eq!(newest(&json!({ "message": "rate limit" }), Number(2, 0), FILES), None);
        let list = json!([release("rust-v3.10", FILES), release("rust-v3.9", FILES), release("rust-v3", FILES)]);
        assert_eq!(newest(&list, Number(3, 1), FILES).unwrap().number.to_string(), "3.10");
        assert_eq!(newest(&list, Number(4, 0), FILES), None);
        assert!(Number::read(RELEASE).is_some_and(|own| own.to_string() == RELEASE));
    }

    #[test]
    fn reads_the_latest_release_from_version_txt() {
        let sha = "a".repeat(64);
        let cli_sha = "b".repeat(64);
        let note = format!(
            "{FILE} for this computer, version 5.18\n\n\
             SHA-256: {sha}\nCommit: 1102bb0d of main\n\nslop.exe SHA-256: {cli_sha}\n"
        );
        assert_eq!(parse_version_note(&note), Some((Number(5, 18), sha.clone())));
        assert_eq!(parse_version_note(&note.replace(&sha, "not-a-hash")), None);
        assert_eq!(parse_version_note("<html>error</html>"), None);

        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/", door.local_addr().unwrap());
        let latest = format!("{base}VERSION.txt");
        let body = note.clone();
        std::thread::spawn(move || {
            for (index, stream) in door.incoming().take(3).enumerate() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let reply = if index != 1 {
                    format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                } else {
                    "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n".to_owned()
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        let offer = look_latest(&latest, &base, Number(5, 16)).unwrap().unwrap();
        let address = format!("{base}rust-v5.18/{FILE}");
        assert_eq!(offer, Offer { number: Number(5, 18), address, sha, size: 5 });
        assert_eq!(look_latest(&latest, &base, Number(5, 18)), Ok(None));
    }

    #[test]
    fn a_download_stays_only_when_it_is_the_file_of_the_release() {
        let folder = folder("download");
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/slop-factory.exe", door.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in door.incoming().take(2) {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello");
            }
        });
        let sha = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".to_owned();
        let good = Offer { number: Number(3, 0), address, sha, size: 5 };
        let file = folder.join(NEXT);
        assert_eq!(load(&good, &file, |_| {}), Ok(()));
        assert_eq!((fs::read(&file).unwrap(), hash_of(&file).unwrap()), (b"hello".to_vec(), good.sha.clone()));
        assert!(load(&Offer { sha: "0".repeat(64), ..good }, &file, |_| {}).is_err());
        assert!(!file.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_open_gives_its_place_back() {
        let folder = folder("change");
        let (own, note) = (folder.join("slop-factory.exe"), folder.join(NOTE));
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let run = |script: String| move |_: &Path| Command::new("sh").args(["-c", &script]).spawn();
        let limit = Duration::from_millis(600);
        let opens = format!("sleep 0.2; rm '{}'; sleep 5", note.display());
        for (script, works) in [("exit 1".to_owned(), false), ("exec sleep 30".to_owned(), false), (opens, true)] {
            fs::write(&own, "old").unwrap();
            fs::write(folder.join(NEXT), "new").unwrap();
            assert_eq!(change(&Place::beside(own.clone()), &note, limit, run(script)).is_ok(), works);
            assert_eq!(read("slop-factory.exe"), if works { "new" } else { "old" });
        }
        assert_eq!(read(BEFORE), "old");
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_is_unpacked_and_takes_the_place_of_the_old_one() {
        let folder = folder("app");
        let make = |app: &Path, words: &str| {
            fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            fs::copy("/bin/echo", app.join("Contents/MacOS/slop-factory")).unwrap();
            let about = format!(
                "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>slop-factory</string>\
                 <key>CFBundleIdentifier</key><string>test.{words}</string></dict></plist>"
            );
            fs::write(app.join("Contents/Info.plist"), about).unwrap();
            let signed = Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(app).output().unwrap();
            assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
        };
        let about = |app: &Path| fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        let (fresh, packed) = (folder.join("made/Slop Factory.app"), folder.join("packed.zip"));
        make(&fresh, "new");
        let zip = |from: &Path| {
            let pack =
                Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(from).arg(&packed).status();
            assert!(pack.unwrap().success());
        };
        zip(&fresh);

        // Its name and its folder are those that the person gave.
        let own = folder.join("My apps/Slop.app");
        make(&own, "old");
        let place = Place::around(&file_in(&own)).unwrap();
        assert_eq!(place.own, own);
        assert!(Place::around(Path::new("/usr/local/bin/slop-factory")).is_err());
        let note = folder.join(NOTE);
        let run = |script: String| move |_: &Path| Command::new("sh").args(["-c", &script]).spawn();
        let limit = Duration::from_millis(600);
        let opens = format!("rm '{}'", note.display());
        for (script, now) in [("exit 1".to_owned(), "test.old"), (opens.clone(), "test.new"), (opens, "test.new")] {
            unpack(&packed, &place.next.with_file_name("new"), &place.next).unwrap();
            let _ = change(&place, &note, limit, run(script));
            assert!(about(&own).contains(now));
        }

        // An app that was changed after it was signed does not take the place.
        fs::write(fresh.join("Contents/Info.plist"), "other").unwrap();
        zip(&fresh);
        assert!(unpack(&packed, &place.next.with_file_name("new"), &place.next).is_err());
        assert!(!place.next.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_threads_are_kept_and_the_note_is_said_once() {
        let folder = folder("backup");
        let data = folder.join("userdata");
        fs::create_dir_all(&data).unwrap();
        for text in ["one", "two"] {
            fs::write(data.join("statev2.sqlite"), text).unwrap();
            back_up(&data).unwrap();
            assert_eq!(fs::read_to_string(folder.join("before-update/statev2.sqlite")).unwrap(), text);
        }
        fs::write(folder.join(NOTE), "old\nNo room.").unwrap();
        assert!(outcome(&folder).unwrap().ends_with("from before. No room."));
        assert_eq!(outcome(&folder), None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn remote_update_needs_a_ready_desktop_and_never_forces_a_restart() {
        let updates = Updates::default();
        assert_eq!(updates.remote(true)["busy"], false);
        lock(&updates.shared).able = true;
        assert_eq!(updates.remote(false)["busy"], false);
        assert_eq!(updates.remote(true)["busy"], true);
        assert!(updates.state().quick);
        assert!(!updates.state().force);
        *lock(&updates.shared) = State { able: true, wanted: true, stage: Stage::Ready, ..State::default() };
        assert_eq!(updates.remote(true)["busy"], true);
        assert!(!updates.state().quick);
        assert!(!updates.state().force);
    }

    #[test]
    fn the_phone_hears_how_far_the_download_is() {
        let updates = Updates::default();
        let offer = Offer { number: Number(5, 145), address: String::new(), sha: String::new(), size: 80_000_000 };
        *lock(&updates.shared) = State {
            able: true,
            wanted: true,
            offer: Some(offer),
            stage: Stage::Loading(20_000_000),
            ..State::default()
        };
        let status = updates.remote(false);
        assert_eq!(status["stage"], "loading");
        assert_eq!(status["received"].as_u64(), Some(20_000_000));
        assert_eq!(status["size"].as_u64(), Some(80_000_000));
        assert_eq!(status["message"], "Downloading the update…");
    }

    #[test]
    fn one_click_looks_and_says_what_it_found() {
        let (mut app, _wire) = crate::app::fake::window();
        let found = |app: &mut App, looking: bool, said: Option<&str>| {
            let said = said.map(str::to_owned);
            *lock(&app.update.shared) = State { able: true, quick: true, looking, said, ..State::default() };
            app.follow_quick();
            (app.update.state().quick, app.update.check_notice.take().map(|(words, _)| words))
        };
        *lock(&app.update.shared) = State { able: true, looking: true, ..State::default() };
        app.open_update();
        assert!(app.sheet.is_none() && app.update.state().quick);
        assert_eq!(found(&mut app, true, None), (true, None));
        let newest = "This is the newest version.";
        assert_eq!(found(&mut app, false, Some(newest)), (false, Some(newest.into())));
        assert!(!app.update.open);
    }

    #[test]
    fn an_update_waits_for_threads_unless_it_is_forced() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let work = |app: &mut App, status: &str| {
            let thread = app.shell.threads.get_mut("b").unwrap();
            (thread.latest_run_id, thread.status) = (Some("r".into()), status.into());
        };
        work(&mut app, "running");
        assert_eq!((app.is_time_to_update(0, false), app.is_time_to_update(0, true)), (false, true));
        work(&mut app, "completed");
        assert!(!app.is_time_to_update(10_000, false));
        // A message that waited starts the next run.
        work(&mut app, "running");
        assert!(!app.is_time_to_update(12_000, false));
        work(&mut app, "completed");
        assert!(!app.is_time_to_update(20_000, false) && app.is_time_to_update(20_000 + CALM, false));

        // Every state of the window can be drawn.
        let offer = Offer { number: Number(9, 0), address: String::new(), sha: String::new(), size: 40_000_000 };
        for stage in [Stage::Rest, Stage::Loading(20_000_000), Stage::Ready] {
            for wanted in [false, true] {
                let state = State { able: true, offer: Some(offer.clone()), stage, wanted, ..State::default() };
                *lock(&app.update.shared) = state;
                app.update.open = true;
                let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
                let input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
                app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
                assert!(app.update.open && app.notice.is_none());
            }
        }
    }

    #[test]
    fn escape_and_outside_click_close_the_update_popup() {
        let (mut app, mut wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
            let input = egui::RawInput { screen_rect: Some(area), events, ..Default::default() };
            app.ctx.clone().run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let offer = Offer { number: Number(9, 0), address: String::new(), sha: String::new(), size: 40_000_000 };
        *lock(&app.update.shared) =
            State { able: true, offer: Some(offer), stage: Stage::Ready, wanted: true, ..State::default() };
        let open = app.shell.threads.get_mut("a").unwrap();
        (open.latest_run_id, open.status) = (Some("r".into()), "running".into());
        draw(&mut app, Vec::new());

        // Escape hides the popup without stopping the running thread or cancelling the waiting update.
        app.update.open = true;
        draw(&mut app, Vec::new());
        let escape = egui::Event::Key {
            key: Key::Escape,
            physical_key: Some(Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![escape]);
        assert!(!app.update.open && app.update.state().wanted);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "thread.stop"));

        // Clicking outside the dialog hides it too, leaving an open sheet behind it untouched.
        app.open_sheet(crate::pages::Sheet::Settings);
        draw(&mut app, Vec::new());
        app.update.open = true;
        draw(&mut app, Vec::new());
        let side = pos2(20.0, 20.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: side,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(&mut app, vec![egui::Event::PointerMoved(side)]);
        draw(&mut app, vec![button(true)]);
        draw(&mut app, vec![button(false)]);
        assert!(!app.update.open);
        assert!(app.update.state().wanted);
        assert_eq!(app.sheet, Some(crate::pages::Sheet::Settings));
    }
}
