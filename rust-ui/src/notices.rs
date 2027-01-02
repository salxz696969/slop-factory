//! Notifications of Windows: a thread is finished or needs the person, or a 5-hour or weekly usage limit reset.

use crate::app::{App, Page};
use crate::clock;
use crate::model::{Group, Shell, Status, Thread};
use crate::webview::notices::{self, Choice, Notice};
use eframe::egui::{Context, ViewportId};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// Minimum reported usage (%) for a window to count as having been used before a reset.
const LIMIT_USED_MIN: f64 = 0.5;
/// Minimum forward jump in `resetsAt` (ms) that proves a new limit window started, not clock jitter.
const LIMIT_SHIFT_MS: i64 = 10 * 60 * 1000;
/// Minimum drop in usage (%) that proves a reset or refresh without waiting for `resetsAt`.
const LIMIT_DROP_MIN: f64 = 10.0;
/// Deduplication window (ms) after notifying for a limit reset.
const LIMIT_COOLDOWN_MS: i64 = 60 * 1000;

/// What a thread needs from the person: words for it, and a key that is another one for the next request.
fn need(thread: &Thread) -> Option<(&'static str, String)> {
    if thread.group() != Group::Input {
        return None;
    }
    let words = match thread.status() {
        Status::Approval => "Approval needed",
        Status::Input => "Question for you",
        Status::Action => "Action needed",
        Status::Request => "Guest request",
        Status::Limited => "Usage limit reached",
        Status::Failed => "Failed",
        Status::Asks => "Question for you",
        Status::Unfinished => "Not finished",
        // Nobody could say how the reply ended, but it did.
        Status::Unchecked => "Ended, not checked",
        // The person did that.
        Status::Stopped => return None,
        _ => "Plan ready",
    };
    let request = thread.pending_runtime_request.as_ref().map(|request| &request.id).filter(|id| !id.is_empty());
    let of = request.or(thread.latest_run_id.as_ref()).cloned().unwrap_or_default();
    Some((words, format!("{words} {of}")))
}

/// When the last reply was finished. One that the person stopped is no news.
fn finished(thread: &Thread) -> Option<i64> {
    let whole = thread.status == "completed" && thread.status() == Status::Ready;
    let told = whole && !thread.latest_run_quiet && !thread.latest_run_stop_requested;
    thread.latest_run_completed_at.filter(|_| told)
}

/// What was known of a thread the last time.
struct Known {
    need: Option<String>,
    finished: Option<i64>,
}

/// What a click on a notification asks to open or answer.
pub enum Clicked {
    Thread { id: String, asked: String, choice: Choice },
    Usage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LimitKind {
    Session,
    Weekly,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LimitKey {
    instance_id: String,
    /// Pool name when an account has more than one (e.g. "Gemini Models"), else empty.
    group: String,
    kind: LimitKind,
}

struct LimitSample {
    key: LimitKey,
    account: String,
    email: String,
    used: f64,
    resets_at: Option<i64>,
}

struct KnownLimit {
    account: String,
    email: String,
    used: f64,
    resets_at: Option<i64>,
    notified_reset: Option<i64>,
    notified_at: Option<i64>,
}

struct LimitNotice {
    key: String,
    title: &'static str,
    text: String,
    from: String,
    who: String,
}

fn pick_limits<'a>(windows: &[&'a Value]) -> [(LimitKind, Option<&'a Value>); 2] {
    let session = windows.iter().copied().find(|window| window["kind"] == "session");
    // Claude also has weekly limits for one model. This is the general one.
    let weekly = windows
        .iter()
        .copied()
        .find(|window| window["id"] == "seven_day")
        .or_else(|| windows.iter().copied().find(|window| window["kind"] == "weekly"));
    [(LimitKind::Session, session), (LimitKind::Weekly, weekly)]
}

fn limit_samples(providers: &[Value]) -> Vec<LimitSample> {
    let mut out = Vec::new();
    for provider in providers.iter().filter(|provider| provider["enabled"] == true) {
        let Some(instance_id) = provider["instanceId"].as_str().filter(|id| !id.is_empty()) else { continue };
        let windows: Vec<&Value> = provider["usageLimits"]["windows"].as_array().into_iter().flatten().collect();
        if windows.is_empty() {
            continue;
        }
        let account = provider["displayName"].as_str().unwrap_or(instance_id);
        let email = provider["auth"]["email"].as_str().map(str::trim).unwrap_or_default();
        let mut names: Vec<&str> = Vec::new();
        for window in &windows {
            if let Some(name) = window["group"].as_str().map(str::trim).filter(|name| !name.is_empty())
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        let mut push = |group: &str, slice: &[&Value]| {
            for (kind, window) in pick_limits(slice) {
                let Some(window) = window else { continue };
                let used = window["usedPercent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0);
                let resets_at = window["resetsAt"].as_str().and_then(clock::parse);
                out.push(LimitSample {
                    key: LimitKey { instance_id: instance_id.to_owned(), group: group.to_owned(), kind },
                    account: account.to_owned(),
                    email: email.to_owned(),
                    used,
                    resets_at,
                });
            }
        };
        if names.len() > 1 {
            for name in names {
                let group_windows: Vec<&Value> = windows
                    .iter()
                    .copied()
                    .filter(|window| window["group"].as_str().map(str::trim) == Some(name))
                    .collect();
                push(name, &group_windows);
            }
        } else {
            push("", &windows);
        }
    }
    out
}

fn update_limit(before: Option<KnownLimit>, sample: &LimitSample, now: i64) -> (bool, KnownLimit) {
    let Some(mut known) = before.filter(|known| known.email == sample.email) else {
        return (
            false,
            KnownLimit {
                account: sample.account.clone(),
                email: sample.email.clone(),
                used: sample.used,
                resets_at: sample.resets_at.filter(|at| *at > now),
                notified_reset: None,
                notified_at: None,
            },
        );
    };
    known.account.clone_from(&sample.account);
    if let Some(done_at) = known.notified_reset {
        if sample.resets_at.is_some_and(|at| (at - done_at).abs() < LIMIT_SHIFT_MS) {
            return (false, known);
        }
        known.used = sample.used;
        known.resets_at = sample.resets_at.filter(|at| *at > now);
        known.notified_reset = None;
        return (false, known);
    }
    let cooling = known.notified_at.is_some_and(|at| now - at < LIMIT_COOLDOWN_MS);
    let was_used = known.used >= LIMIT_USED_MIN;
    let expired = known.resets_at.is_some_and(|at| at <= now);
    let cleared = sample.used <= 0.01;
    let dropped = known.used - sample.used >= LIMIT_DROP_MIN;
    let shifted = known.resets_at.zip(sample.resets_at).is_some_and(|(old, new)| new - old >= LIMIT_SHIFT_MS);
    if was_used && !cooling && (expired || cleared || dropped || shifted) {
        let still_old = expired
            && sample.resets_at.is_some_and(|at| known.resets_at.is_some_and(|old| (at - old).abs() < LIMIT_SHIFT_MS));
        if still_old {
            known.notified_reset = known.resets_at;
            known.used = 0.0;
            known.resets_at = None;
        } else {
            known.used = sample.used;
            known.resets_at = sample.resets_at.filter(|at| *at > now);
        }
        known.notified_at = Some(now);
        return (true, known);
    }
    known.used = sample.used;
    known.resets_at = sample.resets_at.filter(|at| *at > now);
    (false, known)
}

fn unread_counts(shell: &Shell) -> Arc<HashMap<String, usize>> {
    let mut counts = HashMap::new();
    for thread in shell.threads.values().filter(|thread| thread.is_listed()) {
        if thread.group() == Group::Input || (thread.group() == Group::Done && thread.is_unread()) {
            *counts.entry(thread.project_id.clone()).or_insert(0usize) += 1;
        }
    }
    Arc::new(counts)
}

pub struct Notices {
    /// The state of the list that was looked at last.
    changes: Option<u64>,
    known: HashMap<String, Known>,
    shown: HashSet<String>,
    known_limits: HashMap<LimitKey, KnownLimit>,
    shown_limits: HashSet<String>,
    send: mpsc::Sender<Clicked>,
    clicks: mpsc::Receiver<Clicked>,
    registered: bool,
}

impl Default for Notices {
    fn default() -> Self {
        let (send, clicks) = mpsc::channel();
        let (known, shown, known_limits, shown_limits) = Default::default();
        Notices { changes: None, known, shown, known_limits, shown_limits, send, clicks, registered: false }
    }
}

impl Notices {
    /// The threads with news since the last time. One that is seen for the first time has none.
    fn news(&mut self, shell: &Shell) -> Vec<(String, &'static str)> {
        if !shell.loaded || self.changes.replace(shell.changes) == Some(shell.changes) {
            return Vec::new();
        }
        self.known.retain(|id, _| shell.threads.contains_key(id));
        let mut news = Vec::new();
        for thread in shell.threads.values().filter(|it| it.is_listed() && it.group() != Group::Archive) {
            let (words, need) = need(thread).unzip();
            let before = self.known.get(&thread.id);
            let last = before.and_then(|before| before.finished);
            let finished = finished(thread).max(last);
            if let Some(before) = before {
                match words {
                    Some(words) if before.need != need => news.push((thread.id.clone(), words)),
                    None if finished > last => news.push((thread.id.clone(), "Finished")),
                    _ => {}
                }
            }
            self.known.insert(thread.id.clone(), Known { need, finished });
        }
        news
    }

    /// `in_app` is true while any window of the app is in front. `seen` are the threads that the person looks at.
    /// Gives the news, for live talk.
    pub fn follow(
        &mut self,
        shell: &Shell,
        in_app: bool,
        seen: &[String],
        ctx: &Context,
    ) -> Vec<(String, &'static str)> {
        self.shown.retain(|id| {
            // It was seen, or answered on another device, or goes on.
            let waits = shell.threads.get(id).is_some_and(|it| matches!(it.group(), Group::Done | Group::Input));
            let stays = waits && !seen.contains(id);
            if !stays {
                notices::hide(id);
            }
            stays
        });
        let news = self.news(shell);
        if !news.is_empty() {
            let counts = unread_counts(shell);
            for (id, message) in &news {
                if let Some(thread) = shell.threads.get(id) {
                    slop_factory_server::notify_phone(id, &thread.project_id, &thread.title, message, counts.clone());
                }
            }
        }
        if in_app {
            return news;
        }
        for (id, title) in news.iter().cloned() {
            let Some(thread) = shell.threads.get(&id).filter(|_| !seen.contains(&id)) else { continue };
            if !std::mem::replace(&mut self.registered, true) {
                register();
            }
            let from = shell.project(&thread.project_id).map_or("", |project| &project.title);
            // Only a question of yes or no can be answered there. Any other needs the window.
            let request = thread.pending_runtime_request.as_ref().filter(|_| thread.status() == Status::Approval);
            let asked = request.map(|request| request.id.clone()).unwrap_or_default();
            let asks = !asked.is_empty();
            let (send, ctx, clicked) = (self.send.clone(), ctx.clone(), id.clone());
            let notice = Notice { key: &id, title, text: &thread.title, from, asks };
            let shown = notices::show(&notice, move |choice| {
                let _ = send.send(Clicked::Thread { id: clicked.clone(), asked: asked.clone(), choice });
                ctx.request_repaint_of(ViewportId::ROOT);
            });
            match shown {
                Ok(()) => drop(self.shown.insert(id)),
                Err(problem) => eprintln!("The notification was not shown: {problem}"),
            }
        }
        news
    }

    fn limit_news(&mut self, providers: &[Value], now: i64) -> Vec<LimitNotice> {
        let enabled: HashSet<&str> = providers
            .iter()
            .filter(|provider| provider["enabled"] == true)
            .filter_map(|provider| provider["instanceId"].as_str())
            .collect();
        self.known_limits.retain(|key, _| enabled.contains(key.instance_id.as_str()));

        struct Fired {
            instance_id: String,
            group: String,
            account: String,
            email: String,
            session: bool,
            weekly: bool,
        }
        let mut fired: Vec<Fired> = Vec::new();
        let mut record = |instance_id: &str, group: &str, account: &str, email: &str, kind: LimitKind| {
            let pos = fired.iter().position(|it| it.instance_id == instance_id && it.group == group);
            let entry = match pos {
                Some(index) => &mut fired[index],
                None => {
                    fired.push(Fired {
                        instance_id: instance_id.to_owned(),
                        group: group.to_owned(),
                        account: account.to_owned(),
                        email: email.to_owned(),
                        session: false,
                        weekly: false,
                    });
                    fired.last_mut().expect("pushed above")
                }
            };
            match kind {
                LimitKind::Session => entry.session = true,
                LimitKind::Weekly => entry.weekly = true,
            }
        };

        let mut seen = HashSet::new();
        for sample in limit_samples(providers) {
            seen.insert(sample.key.clone());
            let before = self.known_limits.remove(&sample.key);
            let (reset, next) = update_limit(before, &sample, now);
            if reset {
                record(&sample.key.instance_id, &sample.key.group, &sample.account, &sample.email, sample.key.kind);
            }
            self.known_limits.insert(sample.key, next);
        }

        // Also fire timers for enabled accounts whose limits are temporarily unavailable.
        let mut missing: Vec<LimitKey> = self.known_limits.keys().filter(|key| !seen.contains(*key)).cloned().collect();
        missing.sort_by(|a, b| (&a.instance_id, &a.group).cmp(&(&b.instance_id, &b.group)));
        for key in missing {
            let Some(known) = self.known_limits.get_mut(&key) else { continue };
            let cooling = known.notified_at.is_some_and(|at| now - at < LIMIT_COOLDOWN_MS);
            if known.notified_reset.is_none()
                && known.used >= LIMIT_USED_MIN
                && !cooling
                && known.resets_at.is_some_and(|at| at <= now)
            {
                known.notified_reset = known.resets_at;
                known.used = 0.0;
                known.resets_at = None;
                known.notified_at = Some(now);
                record(&key.instance_id, &key.group, &known.account, &known.email, key.kind);
            }
        }

        let mut out = Vec::new();
        for it in fired {
            let (slug, title) = match (it.session, it.weekly) {
                (true, true) => ("both", "5-hour and weekly limits reset"),
                (true, false) => ("5h", "5-hour limit reset"),
                (false, true) => ("weekly", "Weekly limit reset"),
                (false, false) => continue,
            };
            let key = format!("limit:{}:{}:{slug}", it.instance_id, it.group);
            let text = if it.group.is_empty() { it.account.clone() } else { format!("{} · {}", it.account, it.group) };
            let has_email = !it.email.is_empty() && it.email != it.account;
            let from = if has_email { it.email.clone() } else { "Usage".to_owned() };
            let label = if has_email { format!("{} ({})", it.account, it.email) } else { it.account };
            let who = if it.group.is_empty() { label } else { format!("{label} · {}", it.group) };
            out.push(LimitNotice { key, title, text, from, who });
        }
        out
    }

    /// Hides any shown limit reset notifications, e.g. when the person opens the usage page.
    pub fn hide_limits(&mut self) {
        for key in self.shown_limits.drain() {
            notices::hide(&key);
        }
    }

    /// Tells the person when a 5-hour or weekly usage limit resets or refreshes. Returns lines for an in-app toast.
    pub fn follow_limits(
        &mut self,
        providers: &[Value],
        shell: &Shell,
        now: i64,
        in_app: bool,
        ctx: &Context,
    ) -> Vec<String> {
        let resets = self.limit_news(providers, now);
        if resets.is_empty() {
            return Vec::new();
        }
        let counts = unread_counts(shell);
        for reset in &resets {
            slop_factory_server::notify_phone_usage(&reset.key, &reset.who, reset.title, counts.clone());
        }
        let lines: Vec<String> = resets.iter().map(|reset| format!("{}: {}", reset.who, reset.title)).collect();
        if in_app {
            return lines;
        }
        for reset in resets {
            if !std::mem::replace(&mut self.registered, true) {
                register();
            }
            let (send, ctx) = (self.send.clone(), ctx.clone());
            let notice =
                Notice { key: &reset.key, title: reset.title, text: &reset.text, from: &reset.from, asks: false };
            let shown = notices::show(&notice, move |_| {
                let _ = send.send(Clicked::Usage);
                ctx.request_repaint_of(ViewportId::ROOT);
            });
            match shown {
                Ok(()) => drop(self.shown_limits.insert(reset.key)),
                Err(problem) => eprintln!("The notification was not shown: {problem}"),
            }
        }
        lines
    }

    /// How long until the next known 5-hour or weekly limit resets, so a minimized window wakes on time.
    pub fn next_limit_reset(&self, now: i64) -> Option<Duration> {
        let earliest = self
            .known_limits
            .values()
            .filter(|it| it.notified_reset.is_none() && it.used >= LIMIT_USED_MIN)
            .filter_map(|it| it.resets_at)
            .filter(|at| *at > now)
            .min()?;
        Some(Duration::from_millis((earliest - now).max(1) as u64))
    }

    pub fn clicked(&mut self) -> Option<Clicked> {
        self.clicks.try_recv().ok()
    }
}

/// Tells Windows the name and the icon that stand on the notifications.
#[cfg(windows)]
fn register() {
    let write = || -> std::io::Result<()> {
        let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
        let (key, _) = user.create_subkey(format!("Software\\Classes\\AppUserModelId\\{}", notices::APP))?;
        key.set_value("DisplayName", &"Slop Factory")?;
        let Some(folder) = std::env::var_os("LOCALAPPDATA") else { return Ok(()) };
        let folder = std::path::Path::new(&folder).join("SlopFactory");
        std::fs::create_dir_all(&folder)?;
        let icon = folder.join("notification.png");
        std::fs::write(&icon, crate::LOGO)?;
        key.set_value("IconUri", &icon.display().to_string())
    };
    if let Err(problem) = write() {
        eprintln!("The name for notifications was not written down: {problem}");
    }
}

#[cfg(not(windows))]
fn register() {}

impl App {
    /// Whether the person is working in this window right now.
    pub fn is_in_front(&self, window: ViewportId) -> bool {
        // The input of a minimized window stands still. What the first one knows of all windows is always new.
        let info = self.ctx.input_for(ViewportId::ROOT, |input| input.raw.viewports.get(&window).cloned());
        info.is_some_and(|info| info.visible() != Some(false) && (info.focused == Some(true) || self.browser.active))
    }

    /// The thread that the person looks at, if this window is the one they work in.
    pub fn thread_in_front(&self, window: ViewportId) -> Option<String> {
        self.open.clone().filter(|_| self.is_in_front(window) && matches!(self.page, Page::Main) && !self.choosing)
    }

    /// Brings the window to the front with this thread in it.
    pub fn come_with(&mut self, ctx: &Context, window: ViewportId, thread: &str) {
        self.sheet = None;
        self.go_to_thread(thread);
        if let Some(window) = self.browser.window() {
            crate::webview::notices::bring_to_front(window);
        }
        ctx.request_repaint_of(window);
    }

    /// Brings the window to the front with the usage page open.
    pub fn come_with_usage(&mut self, ctx: &Context, window: ViewportId) {
        self.open_sheet(crate::pages::Sheet::Usage);
        if let Some(window) = self.browser.window() {
            crate::webview::notices::bring_to_front(window);
        }
        ctx.request_repaint_of(window);
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::app::fake;
    use crate::webview::notices::{clear, click, shown};
    use crate::windows::Windows;
    use eframe::egui::{RawInput, ViewportInfo};
    use serde_json::{Value, json};

    /// Tells the window about a thread, as the server does.
    fn tell(app: &mut App, id: &str, more: Value) {
        let mut thread = json!({ "id": id, "projectId": "p", "title": id, "lineage": {}, "latestRunId": "r" });
        thread.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        app.shell.apply(json!({ "kind": "thread.updated", "thread": thread }));
    }

    /// A reply that ended, and how the server says that it left the work.
    fn ended(second: u32, kind: &str) -> Value {
        let at = format!("2026-01-01T00:00:{second:02}.000Z");
        json!({ "status": "completed", "latestRunCompletedAt": at, "ending": { "runId": "r", "kind": kind } })
    }

    fn done(second: u32) -> Value {
        ended(second, "done")
    }

    fn working() -> Value {
        json!({ "status": "running", "activityRunStatus": "running" })
    }

    fn asks(id: &str) -> Value {
        let request = json!({ "id": id, "kind": "command" });
        json!({ "status": "waiting", "activityRunStatus": "waiting", "pendingRuntimeRequest": request })
    }

    fn look(ctx: &Context, focused: bool) {
        look_at(ctx, ViewportId::ROOT, ViewportInfo { focused: Some(focused), ..Default::default() });
    }

    /// What the system says of a window. It always comes with the input of the first one.
    fn look_at(ctx: &Context, window: ViewportId, info: ViewportInfo) {
        let mut input = RawInput::default();
        input.viewports.insert(window, info);
        ctx.run_ui(input, |_| {}).textures_delta.clear();
    }

    fn titles() -> Vec<(String, String)> {
        let mut all = shown();
        all.sort();
        all
    }

    fn is(key: &str, title: &str) -> (String, String) {
        (key.to_owned(), title.to_owned())
    }

    #[test]
    fn notifications_only_show_when_not_in_the_app() {
        clear();
        let (mut app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        let mut all = Notices::default();
        look(&ctx, true);
        // What was finished before the start is no news.
        tell(&mut app, "a", done(1));
        tell(&mut app, "b", done(1));
        let follow = |all: &mut Notices, app: &App| {
            let in_app = app.is_in_front(ViewportId::ROOT);
            let seen: Vec<_> = app.thread_in_front(ViewportId::ROOT).into_iter().collect();
            all.follow(&app.shell, in_app, &seen, &ctx);
        };
        follow(&mut all, &app);
        assert_eq!(titles(), []);
        // While the app is focused, no notification fires even for another thread.
        for id in ["a", "b"] {
            tell(&mut app, id, working());
            follow(&mut all, &app);
            tell(&mut app, id, done(9));
        }
        follow(&mut all, &app);
        assert_eq!(titles(), [], "quiet while in the app");
        // Switching away does not retroactively notify for what finished while in the app.
        look(&ctx, false);
        follow(&mut all, &app);
        assert_eq!(titles(), []);
        // Behind another program, finished threads notify once and clear when opened back in the app.
        tell(&mut app, "b", done(20));
        follow(&mut all, &app);
        assert_eq!(titles(), [is("b", "Finished")]);
        tell(&mut app, "b", done(20));
        follow(&mut all, &app);
        assert_eq!(titles().len(), 1);
        look(&ctx, true);
        app.show_thread("b");
        follow(&mut all, &app);
        assert_eq!(titles(), []);
    }

    #[test]
    fn nobody_looks_at_a_minimized_window() {
        let (app, _wire) = fake::window();
        let other = ViewportId::from_hash_of("other");
        for minimized in [false, true] {
            let info = ViewportInfo { focused: Some(true), minimized: Some(minimized), ..Default::default() };
            look_at(&app.ctx, other, info);
            assert_eq!(app.is_in_front(other), !minimized);
            assert_eq!(app.thread_in_front(other).is_none(), minimized);
            assert_eq!(app.thread_in_front(ViewportId::ROOT), None);
        }
    }

    #[test]
    fn each_request_is_told_once_and_goes_with_its_answer() {
        clear();
        let (mut app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        let mut all = Notices::default();
        let mut step = |app: &mut App, more: Value| {
            tell(app, "b", more);
            all.follow(&app.shell, false, &[], &ctx);
            titles()
        };
        assert_eq!(step(&mut app, working()), []);
        assert_eq!(step(&mut app, asks("1")), [is("b", "Approval needed")]);
        clear();
        assert_eq!(step(&mut app, asks("1")), [], "it was told already");
        assert_eq!(step(&mut app, asks("2")), [is("b", "Approval needed")]);
        assert_eq!(step(&mut app, working()), [], "it was answered");
        let mut queued = done(4);
        queued["status"] = "queued".into();
        assert_eq!(step(&mut app, queued), [], "the next message follows at once");
        let mut stopped = done(5);
        stopped["latestRunStopRequested"] = true.into();
        assert_eq!(step(&mut app, stopped), [], "the person stopped it");
        assert_eq!(step(&mut app, json!({ "status": "interrupted" })), []);
        assert_eq!(step(&mut app, json!({ "status": "failed", "lastError": "x" })), [is("b", "Failed")]);
        assert_eq!(step(&mut app, working()), []);
        // Until the server has read the reply nothing is said, and then what it is.
        let mut unread = done(20);
        unread.as_object_mut().unwrap().remove("ending");
        assert_eq!(step(&mut app, unread), []);
        assert_eq!(step(&mut app, ended(20, "asks")), [is("b", "Question for you")]);
        let mut helper = done(30);
        helper["lineage"] = json!({ "relationshipToParent": "subagent" });
        clear();
        assert_eq!(step(&mut app, helper), [], "helpers have no row and say nothing");
    }

    #[test]
    fn a_click_opens_the_thread() {
        clear();
        let (mut app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        look(&ctx, false);
        tell(&mut app, "b", working());
        app.sheet = Some(crate::pages::Sheet::Settings);
        let mut windows = Windows::new(app);
        windows.notify(&ctx);
        tell(windows.first(), "b", done(9));
        windows.notify(&ctx);
        assert_eq!(titles(), [is("b", "Finished")]);
        click("b", Choice::Open);
        windows.notify(&ctx);
        assert_eq!(windows.first().open.as_deref(), Some("b"));
        assert!(windows.first().sheet.is_none());
    }

    #[test]
    fn a_request_can_be_answered_there_but_only_the_one_that_was_shown() {
        clear();
        let (mut app, mut wire) = fake::window();
        let ctx = app.ctx.clone();
        look(&ctx, false);
        tell(&mut app, "b", working());
        let mut windows = Windows::new(app);
        windows.notify(&ctx);
        tell(windows.first(), "b", asks("1"));
        windows.notify(&ctx);
        click("b", Choice::Allow);
        windows.notify(&ctx);
        let (_, sent) = wire.command();
        assert_eq!((&sent["requestId"], &sent["decision"]), (&json!("1"), &json!("accept")));
        assert_ne!(windows.first().open.as_deref(), Some("b"), "nothing comes to the front");
        // The agent asks for something else by now, which the notification did not say.
        tell(windows.first(), "b", asks("2"));
        click("b", Choice::Allow);
        windows.notify(&ctx);
        assert!(!wire.has_asked("orchestration.dispatchCommand", "runtime-request.respond"));
        assert_eq!(windows.first().open.as_deref(), Some("b"));
    }

    fn provider_with(id: &str, name: &str, email: &str, windows: Value) -> Value {
        json!({
            "instanceId": id, "displayName": name, "enabled": true,
            "auth": { "email": email },
            "usageLimits": { "windows": windows },
        })
    }

    #[test]
    fn five_hour_and_weekly_resets_notify_once_and_open_usage_on_click() {
        clear();
        let (mut app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        look(&ctx, false);
        let t0 = clock::parse("2027-01-01T10:00:00.000Z").unwrap();
        let five_h = "2027-01-01T11:00:00.000Z";
        let weekly = "2027-01-04T10:00:00.000Z";
        let t_5h = clock::parse(five_h).unwrap();
        let t_week = clock::parse(weekly).unwrap();
        app.now = t0;
        app.config.providers = vec![provider_with(
            "claude",
            "Claude",
            "a@example.com",
            json!([
                { "id": "five_hour", "kind": "session", "label": "Session", "usedPercent": 80.0, "resetsAt": five_h },
                { "id": "seven_day", "kind": "weekly", "label": "Weekly", "usedPercent": 45.0, "resetsAt": weekly },
            ]),
        )];
        let mut windows = Windows::new(app);
        // Baseline does not notify.
        windows.notify(&ctx);
        assert_eq!(titles(), []);

        // 5-hour reset timestamp arrives while provider still shows stale 80%.
        windows.first().now = t_5h;
        windows.notify(&ctx);
        assert_eq!(titles(), [is("limit:claude::5h", "5-hour limit reset")]);

        // Stale payload again and then provider rolling over to 0% do not notify a second time.
        windows.first().now = t_5h + 1_000;
        windows.notify(&ctx);
        assert_eq!(titles().len(), 1);
        windows.first().config.providers[0]["usageLimits"]["windows"][0] =
            json!({ "id": "five_hour", "kind": "session", "label": "Session", "usedPercent": 0.0 });
        windows.first().now = t_5h + 120_000;
        windows.notify(&ctx);
        assert_eq!(titles().len(), 1);

        // Clicking opens the Usage page and clears the shown limit notifications.
        click("limit:claude::5h", Choice::Open);
        windows.notify(&ctx);
        assert_eq!(windows.first().sheet, Some(crate::pages::Sheet::Usage));
        look(&ctx, true);
        windows.notify(&ctx);
        assert_eq!(titles(), []);

        // Weekly reset arrives later while not in the app.
        look(&ctx, false);
        windows.first().sheet = None;
        windows.first().now = t_week;
        windows.notify(&ctx);
        assert_eq!(titles(), [is("limit:claude::weekly", "Weekly limit reset")]);
    }

    #[test]
    fn early_refresh_and_google_pools_notify_while_unused_and_account_switches_stay_quiet() {
        clear();
        let (app, _wire) = fake::window();
        let ctx = app.ctx.clone();
        let mut all = Notices::default();
        let t0 = clock::parse("2027-01-01T10:00:00.000Z").unwrap();
        let future = "2027-01-01T15:00:00.000Z";
        let providers = vec![
            provider_with(
                "google",
                "Google Antigravity",
                "g@example.com",
                json!([
                    { "id": "gemini-5h", "kind": "session", "group": "Gemini Models", "usedPercent": 60.0, "resetsAt": future },
                    { "id": "gemini-weekly", "kind": "weekly", "group": "Gemini Models", "usedPercent": 0.0, "resetsAt": future },
                    { "id": "3p-5h", "kind": "session", "group": "Claude and GPT models", "usedPercent": 40.0, "resetsAt": future },
                ]),
            ),
            provider_with(
                "codex",
                "Codex",
                "first@example.com",
                json!([{ "id": "primary", "kind": "session", "usedPercent": 90.0, "resetsAt": future }]),
            ),
        ];
        assert!(all.follow_limits(&providers, &app.shell, t0, false, &ctx).is_empty());

        // Early refresh on Gemini 5h (reset credit / quota refresh) notifies; unused weekly does not; switching Codex email does not.
        let mut next = providers.clone();
        next[0]["usageLimits"]["windows"][0]["usedPercent"] = json!(0.0);
        next[1]["auth"]["email"] = json!("second@example.com");
        next[1]["usageLimits"]["windows"][0]["usedPercent"] = json!(0.0);
        let lines = all.follow_limits(&next, &app.shell, t0 + 60_000, false, &ctx);
        assert_eq!(lines, ["Google Antigravity (g@example.com) · Gemini Models: 5-hour limit reset"]);
        assert_eq!(titles(), [is("limit:google:Gemini Models:5h", "5-hour limit reset")]);

        // Simultaneous 5-hour and weekly reset combines into one notification.
        clear();
        let mut both = vec![provider_with(
            "claude",
            "Claude",
            "",
            json!([
                { "id": "five_hour", "kind": "session", "usedPercent": 50.0, "resetsAt": future },
                { "id": "seven_day", "kind": "weekly", "usedPercent": 70.0, "resetsAt": future },
            ]),
        )];
        assert!(all.follow_limits(&both, &app.shell, t0, true, &ctx).is_empty());
        both[0]["usageLimits"]["windows"][0]["usedPercent"] = json!(0.0);
        both[0]["usageLimits"]["windows"][1]["usedPercent"] = json!(0.0);
        let lines = all.follow_limits(&both, &app.shell, t0 + 60_000, true, &ctx);
        assert_eq!(lines, ["Claude: 5-hour and weekly limits reset"]);
        assert_eq!(titles(), [], "in-app returns toast lines without OS notification");
    }
}
