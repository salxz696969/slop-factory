//! Notifications of Windows: a thread is finished or needs the person, and nobody looks at it.

use crate::app::{App, Page};
use crate::model::{Group, Shell, Status, Thread};
use crate::webview::notices::{self, Choice, Notice};
use eframe::egui::{Context, ViewportId};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, mpsc};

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

/// The thread of a notification, the request that it asked about, and what the person did with it.
pub type Clicked = (String, String, Choice);

pub struct Notices {
    /// The state of the list that was looked at last.
    changes: Option<u64>,
    known: HashMap<String, Known>,
    shown: HashSet<String>,
    send: mpsc::Sender<Clicked>,
    clicks: mpsc::Receiver<Clicked>,
    registered: bool,
}

impl Default for Notices {
    fn default() -> Self {
        let (send, clicks) = mpsc::channel();
        let (known, shown) = Default::default();
        Notices { changes: None, known, shown, send, clicks, registered: false }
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
            let mut counts = HashMap::new();
            for thread in shell.threads.values().filter(|thread| thread.is_listed()) {
                if thread.group() == Group::Input || (thread.group() == Group::Done && thread.is_unread()) {
                    *counts.entry(thread.project_id.clone()).or_insert(0usize) += 1;
                }
            }
            let counts = Arc::new(counts);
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
                let _ = send.send((clicked.clone(), asked.clone(), choice));
                ctx.request_repaint_of(ViewportId::ROOT);
            });
            match shown {
                Ok(()) => drop(self.shown.insert(id)),
                Err(problem) => eprintln!("The notification was not shown: {problem}"),
            }
        }
        news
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
}
