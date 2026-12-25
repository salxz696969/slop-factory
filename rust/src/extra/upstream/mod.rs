//! What new releases of T3 Code brought, and what of it the owner wants to have rewritten in Rust.
//! The review comes from a file on GitHub that a cloud task writes, the choices go to a branch there.
//! The files and the tasks are described in `rust-ui/NOTES.md`. Nothing of this reaches an agent.

mod branch;
mod files;
#[cfg(test)]
mod tests;

use crate::registry::{Http, Registry};
use crate::time;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodFilter;
use branch::{Branch, Trouble};
use files::{Change, Kept, State, Unusable};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const REVIEW: &str = "https://raw.githubusercontent.com/salxz696969/slop-factory/cloud/upstream-review/UPSTREAM-REVIEW.json";
const REPO: &str = "https://github.com/salxz696969/slop-factory.git";
const MOST_BODY: usize = 16 * 1024;
const MOST_REVIEW: u64 = 8 * 1024 * 1024;

const MINUTE: i64 = 60_000;
/// How long the last look at GitHub is good for.
const FRESH: i64 = 6 * 60 * MINUTE;
/// The same after one that failed, or while a choice waits.
const AGAIN: i64 = 30 * MINUTE;
/// How often somebody pushes at the same moment before this gives up until later.
const TRIES: usize = 5;

/// What went wrong at the last look, in the words that the page knows.
#[derive(Clone, Copy, Default)]
struct Troubles {
    review: Option<&'static str>,
    send: Option<&'static str>,
    progress: Option<&'static str>,
}

pub struct Upstream {
    review: String,
    repo: String,
    /// A choice that is taken back at once is not sent at all.
    pause: Duration,
    /// Held while the files are read and written.
    troubles: Mutex<Troubles>,
    /// One look at GitHub at a time.
    work: tokio::sync::Mutex<()>,
    /// What the next look is for.
    asks: AtomicBool,
    reads: AtomicBool,
    busy: AtomicBool,
}

impl Upstream {
    fn new(review: &str, repo: &str, pause: Duration) -> Self {
        Upstream {
            review: review.to_owned(),
            repo: repo.to_owned(),
            pause,
            troubles: Mutex::default(),
            work: tokio::sync::Mutex::default(),
            asks: AtomicBool::new(false),
            reads: AtomicBool::new(false),
            busy: AtomicBool::new(false),
        }
    }
}

pub fn register(registry: &mut Registry) {
    let upstream = Upstream::new(REVIEW, REPO, Duration::from_secs(2));
    registry.share(Arc::new(upstream));
    // Only the owner has this scope. Others who were let in cannot choose, and see nothing of it.
    registry.route(
        MethodFilter::POST,
        "/api/upstream",
        Some("access:write"),
        answer,
    );
}

async fn answer(http: Http) -> Response {
    // A page on another local port shares the cookie. Asking for JSON makes its browser ask first.
    let kind = http.request.headers().get("content-type");
    if !kind.is_some_and(|kind| kind.as_bytes().starts_with(b"application/json")) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let body = axum::body::to_bytes(http.request.into_body(), MOST_BODY).await;
    let asked = body
        .ok()
        .and_then(|body| serde_json::from_slice::<Value>(&body).ok());
    let Some(asked) = asked else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let upstream = http.app.shared::<Upstream>();
    let folder = http.app.identity.data_dir.join("upstream");
    let done = {
        let (upstream, folder) = (upstream.clone(), folder.clone());
        tokio::task::spawn_blocking(move || upstream.carry_out(&folder, &asked)).await
    };
    let Ok(Ok(Some((answer, next)))) = done else {
        return match done {
            Ok(Ok(None)) => StatusCode::BAD_REQUEST.into_response(),
            _ => {
                eprintln!("a request about T3 Code updates failed");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        };
    };
    if let Some(reads) = next {
        upstream.start(folder, reads);
    }
    axum::Json(answer).into_response()
}

/// A file is whole or not there: a program that ends in the middle leaves the one before.
fn write(folder: &Path, name: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(folder)?;
    let partial = folder.join(format!("{name}.partial"));
    let mut file = std::fs::File::create(&partial)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(partial, folder.join(name))
}

fn read(folder: &Path, name: &str) -> std::io::Result<Option<String>> {
    match std::fs::read(folder.join(name)) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

const KEPT: &str = "choices.json";
const LAST_REVIEW: &str = "review.json";
const LAST_PROGRESS: &str = "progress.json";

/// `Err(Newer)` when a newer version of this app wrote the choices: this one leaves them alone.
fn kept(folder: &Path) -> std::io::Result<Result<Kept, Unusable>> {
    let Some(text) = read(folder, KEPT)? else {
        return Ok(Ok(Kept::default()));
    };
    match Kept::read(&text) {
        Err(Unusable::Damaged) => {
            // What can still be read by a person is not thrown away.
            let aside = format!("choices-damaged-{}.json", time::now_ms());
            std::fs::rename(folder.join(KEPT), folder.join(aside))?;
            Ok(Ok(Kept::default()))
        }
        kept => Ok(kept),
    }
}

fn save(folder: &Path, kept: &Kept) -> std::io::Result<()> {
    write(folder, KEPT, &serde_json::to_string(kept)?)
}

fn last_progress(folder: &Path) -> std::io::Result<Vec<Value>> {
    let text = read(folder, LAST_PROGRESS)?;
    Ok(text
        .and_then(|text| files::progress(&text).ok())
        .unwrap_or_default())
}

/// The answer, and whether to look at GitHub now: `Some(true)` also reads the review.
type Done = (Value, Option<bool>);

impl Upstream {
    fn hold(&self) -> MutexGuard<'_, Troubles> {
        self.troubles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` for what is no request.
    fn carry_out(&self, folder: &Path, asked: &Value) -> std::io::Result<Option<Done>> {
        let troubles = self.hold();
        let review = read(folder, LAST_REVIEW)?;
        let review = review.and_then(|text| files::review(&text).ok());
        let progress = last_progress(folder)?;
        let mut newer = false;
        let mut kept = kept(folder)?.unwrap_or_else(|_| {
            newer = true;
            Kept::default()
        });
        let (mut refused, mut next) = (None, None);
        match asked["op"].as_str() {
            Some("look") => {
                let age = time::now_ms() - kept.asked;
                let good = if asked["opened"] == true {
                    MINUTE
                } else if kept.answered && kept.waiting.is_empty() {
                    FRESH
                } else {
                    AGAIN
                };
                // A clock that was set back must not stop this for good.
                next = (!newer && !(0..good).contains(&age)).then_some(true);
            }
            Some("seen") if !newer => {
                let releases = review.as_ref().map(versions).unwrap_or_default();
                if kept.seen != releases {
                    kept.seen = releases;
                    save(folder, &kept)?;
                }
            }
            Some("seen") => {}
            Some("choose") => {
                let Some(id) = asked["id"].as_str().filter(|id| files::is_id(id)) else {
                    return Ok(None);
                };
                let state = match asked["state"].as_str() {
                    None if asked["state"].is_null() => None,
                    Some("queued") => Some(State::Queued),
                    Some("dismissed") => Some(State::Dismissed),
                    _ => return Ok(None),
                };
                let choices = kept.choices();
                let mut items = releases(review.as_ref()).flat_map(|it| list(it, "items"));
                refused = if newer {
                    Some("newer")
                } else if progress.iter().any(|it| it["id"] == id) {
                    Some("begun")
                } else if items.all(|it| it["id"] != id) && choices.iter().all(|it| it.id != id) {
                    Some("unknown")
                } else {
                    None
                };
                if refused.is_none() {
                    let at = time::now();
                    let id = id.to_owned();
                    kept.waiting.retain(|it| it.id != id);
                    kept.waiting.push(Change { id, state, at });
                    save(folder, &kept)?;
                    next = Some(false);
                }
            }
            _ => return Ok(None),
        }
        let new = releases(review.as_ref())
            .any(|it| !kept.seen.iter().any(|seen| it["version"] == seen.as_str()));
        let waiting: Vec<_> = kept.waiting.iter().map(|it| &it.id).collect();
        let answer = json!({
            "review": review,
            "choices": kept.choices(),
            "waiting": waiting,
            "progress": progress,
            "new": new,
            "refused": refused,
            "reviewTrouble": troubles.review,
            "sendTrouble": if newer { Some("newer") } else { troubles.send },
            "progressTrouble": troubles.progress,
            "busy": next.is_some() || self.busy.load(Ordering::Acquire),
        });
        Ok(Some((answer, next)))
    }

    /// Looks at GitHub beside everything else. Clicks close together become one look.
    fn start(self: Arc<Self>, folder: PathBuf, reads: bool) {
        self.asks.store(true, Ordering::Release);
        self.reads.fetch_or(reads, Ordering::AcqRel);
        self.busy.store(true, Ordering::Release);
        tokio::spawn(async move {
            let _one = self.work.lock().await;
            if !reads && self.asks.load(Ordering::Acquire) {
                tokio::time::sleep(self.pause).await;
            }
            if self.asks.swap(false, Ordering::AcqRel) {
                let reads = self.reads.swap(false, Ordering::AcqRel);
                self.look(&folder, reads).await;
            }
            // Somebody who asked meanwhile is waiting for the lock.
            self.busy
                .store(self.asks.load(Ordering::Acquire), Ordering::Release);
        });
    }

    async fn look(&self, folder: &Path, reads: bool) {
        let read = async {
            match reads {
                true => Some(self.read_review(folder).await),
                false => None,
            }
        };
        let (review, sent) = tokio::join!(read, self.send(folder));
        let mut troubles = self.hold();
        if let Some(trouble) = review {
            troubles.review = trouble;
        }
        troubles.send = sent.err().map(|trouble| match trouble {
            Trouble::Offline => "offline",
            Trouble::Refused => "refused",
            Trouble::Newer => "newer",
            Trouble::Git => "git",
        });
        if let Some(trouble) = troubles.send {
            eprintln!("the queue for T3 Code updates was not sent: {trouble}");
        }
        let Ok(Ok(mut kept)) = kept(folder) else {
            return;
        };
        if reads {
            (kept.asked, kept.answered) = (time::now_ms(), troubles.review != Some("offline"));
            if save(folder, &kept).is_err() {
                eprintln!("the state of the T3 Code updates could not be written");
            }
        }
    }

    /// Reads the review. What cannot be used leaves the last good copy.
    async fn read_review(&self, folder: &Path) -> Option<&'static str> {
        let address = self.review.clone();
        let answer = tokio::task::spawn_blocking(move || fetch(&address)).await;
        let text = match answer.unwrap_or(Err("offline")) {
            Ok(Some(text)) => text,
            // The first review is still to come.
            Ok(None) => return None,
            Err(trouble) => return Some(trouble),
        };
        match files::review(&text) {
            Ok(_) => {
                let _held = self.hold();
                write(folder, LAST_REVIEW, &text).err().map(|_| "disk")
            }
            Err(Unusable::Newer) => Some("newer"),
            Err(Unusable::Damaged) => Some("damaged"),
        }
    }

    /// Reads the branch and puts the choices that wait on top of it.
    async fn send(&self, folder: &Path) -> Result<(), Trouble> {
        let branch = Branch {
            folder: folder.join("queue.git"),
            address: self.repo.clone(),
        };
        let first = self.try_to_send(folder, &branch).await;
        if first != Err(Trouble::Git) || !branch.folder.exists() {
            return first;
        }
        // The clone is only a copy, and one that was cut off can be damaged.
        std::fs::remove_dir_all(&branch.folder).map_err(|_| Trouble::Git)?;
        self.try_to_send(folder, &branch).await
    }

    async fn try_to_send(&self, folder: &Path, branch: &Branch) -> Result<(), Trouble> {
        for _ in 0..TRIES {
            let tips = branch.tips().await?;
            let [queue, progress] = match &tips.queue {
                Some(tip) => branch.files(tip).await?,
                None => [None, None],
            };
            let begun = self.keep_progress(folder, progress)?;
            let before = {
                let _held = self.hold();
                kept(folder)
                    .map_err(|_| Trouble::Git)?
                    .map_err(|_| Trouble::Newer)?
            };
            let there = match queue.as_deref().map(files::queue) {
                Some(Ok(there)) => Some(there),
                Some(Err(Unusable::Newer)) => return Err(Trouble::Newer),
                // A branch that is gone or a file that is damaged is made again from the copy here, but
                // only when the owner chooses something.
                Some(Err(Unusable::Damaged)) | None => None,
            };
            let mut all = there.clone().unwrap_or_else(|| before.sent.clone());
            // Work that has begun is not taken back, even when this was not known at the click.
            let fits = |it: &&Change| !begun.contains(&it.id);
            for change in before.waiting.iter().filter(fits) {
                files::apply(&mut all, change);
            }
            let same = there.as_ref() == Some(&all) || before.waiting.is_empty();
            // Taking back what was never sent needs no branch.
            let nothing = there.is_none() && all.is_empty();
            if same || nothing || branch.send(&tips, &files::queue_file(&all)).await? {
                let _held = self.hold();
                let now = kept(folder).map_err(|_| Trouble::Git)?;
                let mut now = now.map_err(|_| Trouble::Newer)?;
                now.sent = all;
                now.waiting.retain(|it| !before.waiting.contains(it));
                return save(folder, &now).map_err(|_| Trouble::Git);
            }
        }
        Err(Trouble::Refused)
    }

    /// Keeps the last good word about the work, and says which items it names.
    fn keep_progress(&self, folder: &Path, text: Option<String>) -> Result<Vec<String>, Trouble> {
        let mut troubles = self.hold();
        troubles.progress = None;
        if let Some(text) = text {
            match files::progress(&text) {
                Ok(_) => write(folder, LAST_PROGRESS, &text).map_err(|_| Trouble::Git)?,
                Err(Unusable::Newer) => troubles.progress = Some("newer"),
                Err(Unusable::Damaged) => troubles.progress = Some("damaged"),
            }
        }
        let known = last_progress(folder).map_err(|_| Trouble::Git)?;
        let ids = known.iter().filter_map(|it| it["id"].as_str());
        Ok(ids.map(str::to_owned).collect())
    }
}

fn list<'a>(value: &'a Value, name: &str) -> std::slice::Iter<'a, Value> {
    value[name].as_array().map_or(&[][..], Vec::as_slice).iter()
}

fn releases(review: Option<&Value>) -> std::slice::Iter<'_, Value> {
    review.map_or([].iter(), |review| list(review, "releases"))
}

fn versions(review: &Value) -> Vec<String> {
    let names = list(review, "releases").filter_map(|it| it["version"].as_str());
    names.map(str::to_owned).collect()
}

/// `None` when there is no such file. Nothing about the person goes out.
fn fetch(address: &str) -> Result<Option<String>, &'static str> {
    let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30)));
    #[cfg(test)]
    let config = config.proxy(None);
    let agent: ureq::Agent = config.build().into();
    let mut answer = match agent.get(address).call() {
        Ok(answer) => answer,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(_) => return Err("offline"),
    };
    let body = answer.body_mut().with_config().limit(MOST_REVIEW);
    match body.read_to_vec() {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| "damaged"),
        Err(ureq::Error::BodyExceedsLimit(_)) => Err("damaged"),
        Err(_) => Err("offline"),
    }
}
