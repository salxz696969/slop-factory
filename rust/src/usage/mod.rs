//! What the agents used and what it cost, for the page Usage. As `UsageService.ts`: it asks for
//! each account whether its transcripts may be read, and reads only those of accounts with a yes.
//!
//! Only Claude and Codex, the two agents of this server. Each question looks at the folders again;
//! a transcript is only read when it changed.

mod antigravity;
mod cache;
mod prices;
mod read;
mod sum;

use crate::App;
use crate::core::accounts::{self, Account};
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::{paths, time};
use cache::{Cache, Known};
use prices::Prices;
use read::{Agent, Record, Speed};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const DAY: f64 = 86_400_000.0;
/// A transcript that was last written shortly before the first day can belong to it elsewhere.
const SLACK: f64 = 1.5 * DAY;
const CONTRACT: u64 = 6;
/// Between two tries to get the list of prices.
const PAUSE: i64 = 60_000;

#[derive(Default)]
struct PriceList {
    prices: Arc<Prices>,
    status: Option<&'static str>,
    fetched: Option<i64>,
    failed: Option<i64>,
    /// Models that the newest list does not have either.
    checked: HashSet<Arc<str>>,
    loaded: bool,
}

#[derive(Default)]
struct Usage {
    cache: tokio::sync::Mutex<Option<Cache>>,
    list: Mutex<PriceList>,
    fetching: tokio::sync::Mutex<()>,
}

pub fn register(registry: &mut Registry) {
    registry.share(Arc::new(Usage::default()));
    registry.method("server.getUsageSummary", "diagnostics:read", summary);
    registry.method(
        "server.refreshUsageRates",
        "diagnostics:read",
        |call| async move {
            get_prices(&call.app, true).await?;
            let list = call.app.shared::<Usage>();
            Ok(Ok(list.pricing().1.to_string()))
        },
    );
}

// --- The list of prices ---

impl Usage {
    fn list(&self) -> std::sync::MutexGuard<'_, PriceList> {
        self.list.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn pricing(&self) -> (Arc<Prices>, Value) {
        let list = self.list();
        let about = json!({
            "status": list.status.unwrap_or("unavailable"),
            "source": prices::LIST,
            "fetchedAt": list.fetched.map(time::iso),
            "knownModels": list.prices.len(),
        });
        (list.prices.clone(), about)
    }
}

const PRICE_FILE: &str = "usage-model-rates.json";

async fn load_prices(app: &App) -> Result<(), Failure> {
    let usage = app.shared::<Usage>();
    if usage.list().loaded {
        return Ok(());
    }
    let path = app.identity.data_dir.join(PRICE_FILE);
    let saved = tokio::task::spawn_blocking(move || {
        let saved: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let prices = prices::read(&saved["document"]);
        let fetched = saved["fetchedAtMs"].as_f64()?;
        (!prices.is_empty()).then_some((prices, fetched as i64))
    })
    .await?;
    let mut list = usage.list();
    if !std::mem::replace(&mut list.loaded, true)
        && let Some((prices, fetched)) = saved
    {
        list.prices = Arc::new(prices);
        list.fetched = Some(fetched);
        list.status = Some("cached");
    }
    Ok(())
}

/// Gets a new list when the old one is a day old, or a minute with `now`.
async fn get_prices(app: &App, now: bool) -> Result<(), Failure> {
    load_prices(app).await?;
    let usage = app.shared::<Usage>();
    let is_due = move |list: &PriceList| {
        let age = |at: Option<i64>| at.map_or(i64::MAX, |at| time::now_ms() - at);
        age(list.fetched) >= if now { PAUSE } else { DAY as i64 } && age(list.failed) >= PAUSE
    };
    let has_some = {
        let list = usage.list();
        if !is_due(&list) {
            return Ok(());
        }
        !list.prices.is_empty()
    };
    let (data_dir, shared) = (app.identity.data_dir.clone(), usage.clone());
    let work = async move {
        let _alone = shared.fetching.lock().await;
        if !is_due(&shared.list()) {
            return;
        }
        let asked = time::now_ms();
        let found = tokio::task::spawn_blocking(move || {
            let (document, prices) = prices::fetch()?;
            let saved = json!({ "fetchedAtMs": asked, "document": document }).to_string();
            let _ = crate::activity::replace(&data_dir.join(PRICE_FILE), saved.as_bytes());
            Some(prices)
        })
        .await;
        let mut list = shared.list();
        if let Ok(Some(prices)) = found {
            list.prices = Arc::new(prices);
            (list.fetched, list.failed) = (Some(asked), None);
            list.status = Some("fresh");
        } else {
            list.failed = Some(time::now_ms());
            if !list.prices.is_empty() {
                list.status = Some("cached");
            }
        }
    };
    if has_some && !now {
        // The old prices do until the new ones are there.
        usage.list().status = Some("cached");
        tokio::spawn(work);
    } else {
        work.await;
    }
    Ok(())
}

// --- Where the transcripts are ---

struct Source {
    agent: Agent,
    /// The name of the folder, as the app shows it.
    folder: PathBuf,
    roots: Vec<PathBuf>,
}

/// The folders of an account, the most important one first.
fn folders(account: &Account, data_dir: &Path) -> Vec<PathBuf> {
    let home = account.conversations_home();
    if account.driver == accounts::CLAUDE {
        return vec![home.join("projects")];
    }
    if account.driver == accounts::GOOGLE {
        return vec![home.join("antigravity-cli").join("conversations")];
    }
    let name: String = account
        .id
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    vec![
        home.join("sessions"),
        home.join("archived_sessions"),
        data_dir.join("usage").join("codex-samples").join(name),
    ]
}

/// The real place, also of a folder that is not there yet.
fn real(folder: &Path) -> PathBuf {
    let fallback = || {
        let parent = paths::real(folder.parent()?)?;
        Some(parent.join(folder.file_name()?))
    };
    paths::real(folder)
        .or_else(fallback)
        .unwrap_or_else(|| folder.to_owned())
}

/// Whether this app can read the history of an account's agent.
fn has_history(account: &Account) -> bool {
    matches!(
        account.driver,
        accounts::CLAUDE | accounts::CODEX | accounts::GOOGLE
    )
}

fn agent_of(account: &Account) -> Agent {
    match account.driver {
        accounts::CLAUDE => Agent::Claude,
        accounts::GOOGLE => Agent::Antigravity,
        _ => Agent::Codex,
    }
}

/// Two accounts can share a folder; it counts once.
fn sources(accounts: &[&Account], data_dir: &Path) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    for account in accounts {
        let agent = agent_of(account);
        let all: Vec<PathBuf> = folders(account, data_dir)
            .iter()
            .map(|one| real(one))
            .collect();
        let is_known = |root: &PathBuf| {
            let mut same = out.iter().filter(|source| source.agent == agent);
            same.any(|source| source.roots.contains(root))
        };
        let mut roots: Vec<PathBuf> = Vec::new();
        for root in &all {
            if !is_known(root) && !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        let folder = all[0].clone();
        let held = out
            .iter_mut()
            .find(|source| source.agent == agent && source.folder == folder);
        if let Some(held) = held {
            held.roots.extend(roots);
        } else if !roots.is_empty() {
            out.push(Source {
                agent,
                folder,
                roots,
            });
        }
    }
    out
}

/// Which disk and folder it is, so that two servers on one computer do not count it twice.
fn folder_id(folder: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(folder)
            .map(|known| format!("{}:{}", known.dev(), known.ino()))
            .unwrap_or_default()
    }
    #[cfg(windows)]
    {
        winapi_util::Handle::from_path_any(folder)
            .and_then(winapi_util::file::information)
            .map(|known| format!("{}:{}", known.volume_serial_number(), known.file_index()))
            .unwrap_or_default()
    }
}

/// The name of this computer, shared with other servers that use the same home.
fn host_id(app: &App) -> String {
    if let Ok(id) = std::env::var("T3CODE_HOST_ID")
        && !id.trim().is_empty()
    {
        return id.trim().to_owned();
    }
    let path = app.identity.data_dir.with_file_name("usage-host-id");
    let name = app.identity.hostname();
    let read = || {
        let id = std::fs::read_to_string(&path).ok()?;
        Some(id.trim().to_owned()).filter(|id| !id.is_empty())
    };
    read().unwrap_or_else(|| {
        if !path.exists() {
            let _ = crate::activity::replace(&path, format!("{name}\n").as_bytes());
        }
        name.to_owned()
    })
}

// --- Reading ---

/// What the transcripts of one source say.
struct Scanned {
    files: Vec<PathBuf>,
    missing: bool,
    message: Option<String>,
    id: String,
}

/// Reads what changed in the folders of a source. Gives back whether the cache is another one now.
fn scan(cache: &mut Cache, source: &Source, since: f64, until: f64) -> (Scanned, bool) {
    let there: Vec<PathBuf> = source
        .roots
        .iter()
        .filter(|root| root.try_exists().unwrap_or(true))
        .cloned()
        .collect();
    let name = source.agent.name();
    let (id, mut changed) = cache.source_id(source);
    let mut files = Vec::new();
    let mut message = None;
    if !there.is_empty() {
        let (found, mut failed) = read::find(&there, since, source.agent);
        let old = |found: &read::Found| {
            cache.files.get(&found.path).is_none_or(|known| {
                known.size != found.size || known.changed != found.changed || &*known.agent != name
            })
        };
        let to_read: Vec<&read::Found> = found.iter().filter(|found| old(found)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let read = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..to_read.len().min(4) {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(found) = to_read.get(at) else { break };
                        let parsed = read::file(&found.path, source.agent);
                        let mut read = read.lock().unwrap_or_else(|held| held.into_inner());
                        read.push((*found, parsed));
                    }
                });
            }
        });
        let read = read.into_inner().unwrap_or_else(|held| held.into_inner());
        for (found, parsed) in read {
            // One that could not be read keeps what it said before.
            let Some(parsed) = parsed else {
                failed += 1;
                continue;
            };
            let known = Known::new(found, source.agent, parsed);
            cache.files.insert(found.path.clone(), known);
            changed = true;
        }
        files.extend(found.into_iter().map(|found| found.path));
        // Codex packed it, so it is the same one.
        for path in &files {
            if path.to_string_lossy().ends_with(".jsonl.zst") {
                let plain = path.with_extension("");
                if !files.contains(&plain) {
                    changed |= cache.files.shift_remove(&plain).is_some();
                }
            }
        }
        if failed > 0 {
            message = Some(format!(
                "{failed} transcript path(s) could not be read; usage may be incomplete."
            ));
        } else if there[0] != source.roots[0] {
            message =
                Some("Active transcript directory is missing; usage may be incomplete.".to_owned());
        }
    }
    // What was deleted since still counts.
    let live: HashSet<&PathBuf> = files.iter().collect();
    let gone: Vec<PathBuf> = cache
        .files
        .iter()
        .filter(|(path, known)| {
            &*known.agent == name
                && known.changed >= until
                && !live.contains(path)
                && source.roots.iter().any(|root| path.starts_with(root))
        })
        .map(|(path, _)| path.clone())
        .collect();
    drop(live);
    files.extend(gone);
    let scanned = Scanned {
        files,
        missing: there.is_empty(),
        message,
        id,
    };
    (scanned, changed)
}

/// The speed of turns of Codex whose transcript does not say it, from the thread that asked.
async fn speeds(app: &App, asked: Vec<Record>) -> Result<HashMap<Box<str>, Speed>, Failure> {
    if asked.is_empty() {
        return Ok(HashMap::new());
    }
    app.db
        .read(move |tx| {
            // The first time that the run was at work says what was chosen, before any change.
            let mut find = tx.prepare_cached(
                "SELECT json_extract(a.payload_json, '$.nativeThreadId'),
                   (SELECT json_extract(e.payload_json, '$.modelSelection')
                    FROM orchestration_events e INDEXED BY orchestration_events_v2_run_updated_idx
                    WHERE e.aggregate_kind = 'thread' AND e.stream_id = a.thread_id
                      AND e.application_event_version = 2 AND e.event_type = 'run.updated'
                      AND json_extract(e.payload_json, '$.status') = 'running'
                      AND json_extract(e.payload_json, '$.id') = a.run_id
                      AND json_extract(e.payload_json, '$.activeAttemptId') = a.attempt_id
                    ORDER BY e.sequence LIMIT 1),
                   json_extract(t.payload_json, '$.nativeTurnRef.nativeId')
                 FROM orchestration_v2_projection_provider_turns t
                 LEFT JOIN orchestration_v2_projection_run_attempts a
                   ON a.attempt_id = t.run_attempt_id AND a.thread_id = t.thread_id
                  AND a.provider_thread_id = t.provider_thread_id
                 WHERE json_extract(t.payload_json, '$.nativeTurnRef.driver') = 'codex'
                   AND json_extract(t.payload_json, '$.nativeTurnRef.nativeId')
                     IN (SELECT value FROM json_each(?1))",
            )?;
            let turns: HashSet<&str> = asked
                .iter()
                .filter_map(|record| record.unknown_speed.as_deref())
                .collect();
            let mut found: HashMap<String, Vec<(Option<String>, Value)>> = HashMap::new();
            let mut rows = find.query([json!(turns).to_string()])?;
            while let Some(row) = rows.next()? {
                let selection: Option<String> = row.get(1)?;
                let selection = selection.and_then(|text| serde_json::from_str(&text).ok());
                found
                    .entry(row.get(2)?)
                    .or_default()
                    .push((row.get(0)?, selection.unwrap_or_default()));
            }
            let mut out = HashMap::new();
            for record in asked {
                let Some(turn) = record.unknown_speed else {
                    continue;
                };
                // Two turns with one name say nothing.
                if let Some([(Some(thread), selection)]) = found.get(&*turn).map(Vec::as_slice)
                    && **thread == *record.session
                    && selection["model"] == *record.model
                    && let Some(speed) = speed_in(selection)
                {
                    out.insert(turn, speed);
                }
            }
            Ok(out)
        })
        .await
}

fn speed_in(selection: &Value) -> Option<Speed> {
    let option = |id: &str| {
        let options = selection["options"].as_array().into_iter().flatten();
        options
            .filter(|option| option["id"] == id)
            .map(|option| &option["value"])
            .next()
    };
    match option("serviceTier") {
        None if option("fastMode") == Some(&json!(true)) => Some(Speed::Fast),
        None => Some(Speed::Standard),
        Some(tier) => match tier.as_str()? {
            "fast" | "priority" => Some(Speed::Fast),
            "ultrafast" => Some(Speed::Ultrafast),
            "default" | "standard" => Some(Speed::Standard),
            _ => None,
        },
    }
}

/// A conversation of Codex can be in two files, when one was moved while it was read. Then equal
/// requests are copies, except those within one file.
fn in_two_files(cache: &Cache, scanned: &[(Source, Scanned)]) -> HashSet<Arc<str>> {
    let mut first: HashMap<Arc<str>, &PathBuf> = HashMap::new();
    let mut out = HashSet::new();
    let codex = scanned
        .iter()
        .filter(|(source, _)| source.agent == Agent::Codex);
    for path in codex.flat_map(|(_, scanned)| &scanned.files) {
        let Some(known) = cache.files.get(path) else {
            continue;
        };
        for record in known.records.iter().chain(&known.tail) {
            if record.session.is_empty() {
                continue;
            }
            match first.get(&record.session) {
                None => {
                    first.insert(record.session.clone(), path);
                }
                Some(before) if *before != path => {
                    out.insert(record.session.clone());
                }
                Some(_) => {}
            }
        }
    }
    out
}

// --- The answer ---

fn refused(detail: &str) -> Outcome {
    Ok(Err(failed(json!({
        "_tag": "UsageReadError", "reason": "invalidWindow", "detail": detail,
        "message": format!("Usage read failed (invalidWindow): {detail}"),
    }))))
}

fn day_start(day: &str) -> Option<f64> {
    day.parse::<jiff::civil::Date>().ok()?;
    read::millis(&json!(format!("{day}T00:00:00Z")))
}

async fn summary(call: Call) -> Outcome {
    let begun = Instant::now();
    let (app, asked) = (&call.app, &call.payload);
    let (since_day, until_day, zone) = (
        call.text("sinceDay"),
        call.text("untilDay"),
        call.text("timeZone"),
    );
    if since_day > until_day {
        return refused(&format!(
            "sinceDay '{since_day}' is after untilDay '{until_day}'"
        ));
    }
    let hours = if asked["resolution"] == "hour" {
        let (Some(since), Some(until)) = (
            read::millis(&asked["sinceTime"]),
            read::millis(&asked["untilTime"]),
        ) else {
            return refused("Hourly usage requires valid sinceTime and untilTime instants");
        };
        if until <= since || until - since > DAY {
            return refused("Hourly usage window must be greater than zero and at most 24 hours");
        }
        Some((since, until))
    } else {
        None
    };
    let Some(first_day) = day_start(&since_day) else {
        return refused(&format!("sinceDay '{since_day}' is not a valid date"));
    };
    let since = hours.map_or(first_day, |(since, _)| since) - SLACK;
    let settings = app.settings.get();
    let answers = &settings["providerInstances"];
    let all = accounts::known(app);
    // Claude first, because the first copy of a request counts.
    let mut all: Vec<&Account> = all
        .iter()
        .filter(|account| account.enabled && has_history(account))
        .collect();
    all.sort_by_key(|account| account.driver != accounts::CLAUDE);
    let answered = |account: &Account| answers[&account.id]["usageAccess"].as_str();
    let allowed: Vec<&Account> = all
        .iter()
        .filter(|account| answered(account) == Some("allowed"))
        .copied()
        .collect();
    let data_dir = app.identity.data_dir.clone();
    let requests: Vec<Value> = all
        .iter()
        .filter(|account| answered(account).is_none())
        .map(|account| {
            json!({
                "instanceId": account.id,
                "driver": account.driver,
                "provider": agent_of(account).name(),
                "paths": folders(account, &data_dir),
            })
        })
        .collect();

    let keep = match &settings["usageHistoryRetentionDays"] {
        Value::Null => 92.0 * DAY,
        days => days.as_f64().map_or(f64::INFINITY, |days| days * DAY),
    };
    let oldest = (time::now_ms() as f64 - keep).max(0.0);
    if allowed.is_empty() && asked["provisional"] == true {
        load_prices(app).await?;
    } else {
        get_prices(app, false).await?;
    }
    let usage = app.shared::<Usage>();
    let mut held = usage.cache.lock().await;
    let sources = sources(&allowed, &data_dir);
    // The cache goes along and comes back. When this answer is cut off, the next one loads it again.
    let taken = held.take();
    let (cache, scanned) = tokio::task::spawn_blocking(move || {
        let mut cache = taken.unwrap_or_else(|| Cache::load(&data_dir));
        let mut changed = false;
        let scanned: Vec<(Source, Scanned)> = sources
            .into_iter()
            .map(|source| {
                let (scanned, more) = scan(&mut cache, &source, since, since.max(oldest));
                changed |= more;
                (source, scanned)
            })
            .collect();
        let before = cache.files.len();
        let listed: HashSet<&PathBuf> = scanned
            .iter()
            .flat_map(|(_, scanned)| &scanned.files)
            .collect();
        cache
            .files
            .retain(|path, known| known.changed >= oldest || listed.contains(path));
        drop(listed);
        if (changed || cache.files.len() != before)
            && let Err(error) = cache.save(&data_dir)
        {
            eprintln!("What the agents used could not be saved: {error}");
        }
        (cache, scanned)
    })
    .await?;
    let cache = Arc::new(cache);
    let answer = add_up(
        app,
        &cache,
        scanned,
        sum::Window::new(&zone, &since_day, &until_day, hours),
        asked,
        &settings,
    )
    .await;
    *held = Arc::into_inner(cache);
    drop(held);
    let (buckets, sources, pricing) = answer?;

    let filter = sum::Filter::in_order(&asked["modelFilter"]);
    let mark = json!([
        CONTRACT,
        zone,
        since_day,
        until_day,
        asked["resolution"],
        asked["sinceTime"],
        asked["untilTime"],
        filter,
        buckets,
    ]);
    let revision = {
        use base64::Engine;
        let digest = Sha256::digest(mark.to_string());
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
    };
    let mut out = json!({
        "contractVersion": CONTRACT,
        "readAt": time::now(),
        "timeZone": zone,
        "sinceDay": since_day,
        "untilDay": until_day,
        "buckets": buckets,
        "sources": sources,
        "pricing": pricing,
        "scanDurationMs": begun.elapsed().as_millis() as u64,
        "accessRequests": requests,
        "revision": revision,
    });
    if let Some(filter) = filter {
        out["modelFilter"] = filter;
    }
    if asked["ifRevision"] == revision.as_str() {
        out["buckets"] = json!([]);
        out["notModified"] = json!(true);
    }
    Ok(Ok(out.to_string()))
}

async fn add_up(
    app: &App,
    cache: &Arc<Cache>,
    scanned: Vec<(Source, Scanned)>,
    window: sum::Window,
    asked: &Value,
    settings: &Value,
) -> Result<(Vec<Value>, Vec<Value>, Value), Failure> {
    let usage = app.shared::<Usage>();
    let (names, own) = (sum::names(settings), prices::own(settings));
    let all = || {
        scanned.iter().flat_map(|(_, scanned)| {
            let known = scanned
                .files
                .iter()
                .filter_map(|path| cache.files.get(path));
            known.flat_map(|known| known.records.iter().chain(&known.tail))
        })
    };
    let models: HashSet<Arc<str>> = all()
        .filter(|record| record.key.is_some() || window.has(record.at))
        .map(|record| names.get(&*record.model).unwrap_or(&record.model).clone())
        .filter(|model| !own.contains_key(model.trim()))
        .collect();
    let unlisted: Vec<Arc<str>> = {
        let list = usage.list();
        models
            .into_iter()
            .filter(|model| {
                !list.checked.contains(model) && prices::is_unlisted(&list.prices, model)
            })
            .collect()
    };
    // A newer list may have a model that came out since.
    if !unlisted.is_empty() {
        get_prices(app, true).await?;
        let mut list = usage.list();
        if list.fetched.is_some_and(|at| time::now_ms() - at < PAUSE) {
            list.checked.extend(unlisted);
        }
    }
    let unknown = all()
        .filter(|record| record.unknown_speed.is_some() && window.has(record.at))
        .cloned()
        .collect();
    let speeds = speeds(app, unknown).await.unwrap_or_default();
    let (prices, pricing) = usage.pricing();
    let host = host_id(app);
    let (cache, filter) = (cache.clone(), asked["modelFilter"].clone());
    let (buckets, sources) = tokio::task::spawn_blocking(move || {
        let twice = in_two_files(&cache, &scanned);
        let mut adder = sum::Adder::new(&window, &prices, &own, &names, &filter);
        let mut sources = Vec::new();
        for (source, scanned) in &scanned {
            sources.push(add_source(
                &mut adder, &window, &cache, source, scanned, &twice, &speeds, &host,
            ));
        }
        (adder.finish(), sources)
    })
    .await?;
    Ok((buckets, sources, pricing))
}

#[allow(clippy::too_many_arguments, reason = "one step of a longer function")]
fn add_source(
    adder: &mut sum::Adder,
    window: &sum::Window,
    cache: &Cache,
    source: &Source,
    scanned: &Scanned,
    twice: &HashSet<Arc<str>>,
    speeds: &HashMap<Box<str>, Speed>,
    host: &str,
) -> Value {
    let folder: Arc<str> = source.folder.to_string_lossy().into();
    let (mut read, mut skipped, mut malformed) = (0, 0, 0);
    let mut sessions: HashSet<Arc<str>> = HashSet::new();
    for path in &scanned.files {
        let Some(known) = cache.files.get(path) else {
            continue;
        };
        let wrong = known.malformed.iter().filter(|at| window.has(**at)).count();
        malformed += wrong;
        let mut used = false;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for record in known.records.iter().chain(&known.tail) {
            if record.key.is_none() && !window.has(record.at) {
                continue;
            }
            used = true;
            let speed = record
                .unknown_speed
                .as_ref()
                .and_then(|turn| speeds.get(turn));
            let mut record = std::borrow::Cow::Borrowed(record);
            if let Some(speed) = speed {
                record.to_mut().speed = *speed;
            }
            if twice.contains(&record.session) {
                let totals = &record.totals;
                let key = json!([
                    "codex",
                    &*record.session,
                    record.at,
                    &*record.model,
                    totals.input,
                    totals.cached,
                    totals.written,
                    totals.output,
                    totals.reasoning,
                ])
                .to_string();
                let count = seen.entry(key.clone()).or_default();
                *count += 1;
                record.to_mut().key = Some(format!("{key}:{count}").into());
            }
            if adder.add(source.agent, &record, &folder) && !record.session.is_empty() {
                sessions.insert(record.session.clone());
            }
        }
        if used {
            read += 1;
        } else if wrong > 0 {
            skipped += 1;
        }
    }
    let missing = scanned
        .missing
        .then(|| "No transcript directory on this environment.".to_owned());
    let mut message = scanned.message.clone().or(missing);
    if malformed > 0 {
        let more = format!(
            "{malformed} malformed or inconsistent usage record(s) were skipped; usage may be incomplete."
        );
        message = Some(message.map_or(more.clone(), |message| format!("{message} {more}")));
    }
    json!({
        "fingerprint": {
            "hostId": host,
            "provider": source.agent.name(),
            "resolvedHomePath": source.folder,
            "volumeId": scanned.id,
        },
        "status": if scanned.missing && read == 0 {
            "missing"
        } else if malformed > 0 || scanned.message.is_some() {
            "partial"
        } else {
            "ok"
        },
        "scannedFiles": read,
        "skippedFiles": skipped,
        "malformedRecords": malformed,
        "distinctSessions": sessions.len(),
        "message": message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_a_deleted_transcript_said() {
        let folder = std::env::temp_dir().join(time::uuid());
        let home = folder.join("home");
        std::fs::create_dir_all(home.join("projects")).unwrap();
        let file = home.join("projects").join("a.jsonl");
        let line = |id: &str, output: u64| {
            json!({ "type": "assistant", "timestamp": "2026-12-20T23:30:00Z", "sessionId": "s",
                "message": { "id": id, "model": "m", "usage": { "output_tokens": output } } })
        };
        // The same request twice, and a last line without an end.
        let text = format!("{}\n{}\n{}", line("a", 1), line("a", 5), line("b", 7));
        std::fs::write(&file, text).unwrap();
        let source = Source {
            agent: Agent::Claude,
            folder: home.join("projects"),
            roots: vec![home.join("projects")],
        };
        let outputs = |cache: &Cache| -> Vec<f64> {
            let known = cache.files.values();
            let records = known.flat_map(|known| known.records.iter().chain(&known.tail));
            records.map(|record| record.totals.output).collect()
        };
        let mut cache = Cache::load(&folder);
        assert!(scan(&mut cache, &source, 0.0, 0.0).1);
        assert_eq!(outputs(&cache), [5.0, 7.0]);
        assert!(!scan(&mut cache, &source, 0.0, 0.0).1);
        cache.save(&folder).unwrap();
        std::fs::remove_dir_all(&home).unwrap();
        let mut cache = Cache::load(&folder);
        let (scanned, _) = scan(&mut cache, &source, 0.0, 0.0);
        assert!(scanned.missing && scanned.files == [file]);
        assert_eq!(outputs(&cache), [5.0, 7.0]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_day_is_that_of_the_person() {
        let at = read::millis(&json!("2026-12-20T23:30:00Z")).unwrap();
        for (zone, day, has) in [
            ("UTC", "2026-12-20", true),
            ("Asia/Tokyo", "2026-12-20", false),
            ("Asia/Tokyo", "2026-12-21", true),
            ("Nowhere", "2026-12-20", true),
        ] {
            assert_eq!(sum::Window::new(zone, day, day, None).has(at), has);
        }
    }
}
