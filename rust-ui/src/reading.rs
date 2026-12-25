//! When a reply counts as read. One that is done goes to Archive then, so a glance or a wrong key is not enough: the
//! thread has to be on the screen for some seconds while somebody is there.

use crate::actions::Done;
use crate::app::App;
use crate::log::Area;
use crate::model::{Group, Status, Thread};
use serde_json::json;
use std::time::Duration;

/// So long the person looks at a reply until it is read, in milliseconds.
const READ_AFTER: i64 = 10_000;

/// How the person looks at the open thread.
#[derive(Default)]
pub struct Reading {
    /// It came to the screen since the last picture, which somebody did.
    opened: bool,
    /// The end of the reply, and since when the person looks at it.
    looked: Option<(i64, i64)>,
    /// The end of a reply that was marked as unread here. It stays so until the thread is opened again.
    kept: Option<i64>,
}

impl App {
    pub fn begin_reading(&mut self) {
        self.reading = Reading { opened: true, ..Reading::default() };
        if self.is_side {
            self.visit();
        }
    }

    fn can_be_read(&self, thread: &Thread) -> bool {
        let hidden = self.sheet.is_some() || self.choosing || self.views_cover_chat();
        let kept = self.reading.kept.is_some() && self.reading.kept == thread.latest_run_completed_at;
        // Words in the box are an answer that is not sent yet.
        let waits = thread.status() == Status::Checking || self.has_draft(&thread.id);
        thread.is_unread() && !hidden && !kept && !waits
    }

    /// Counts the seconds. A window that nobody touches after the reply came does not count: the person may be away.
    pub fn read_open(&mut self, focused: bool, active: bool) {
        let opened = std::mem::take(&mut self.reading.opened);
        let thread = self.open_thread().filter(|thread| focused && self.can_be_read(thread));
        let Some(done) = thread.and_then(|thread| thread.latest_run_completed_at) else {
            self.reading.looked = None;
            return;
        };
        let since = match self.reading.looked {
            Some((known, since)) if known == done => since,
            _ if opened || active => self.now,
            _ => {
                self.reading.looked = None;
                return;
            }
        };
        self.reading.looked = Some((done, since));
        let left = READ_AFTER - (self.now - since);
        if left > 0 {
            self.ctx.request_repaint_after(Duration::from_millis(left.unsigned_abs()));
            return;
        }
        self.reading.looked = None;
        self.visit();
    }

    /// Tells the server that the person has read the open thread up to its last reply.
    pub fn visit(&mut self) {
        let Some(thread) = self.open_thread().filter(|thread| thread.is_unread()) else { return };
        let (id, was_done) = (thread.id.clone(), thread.group() == Group::Done);
        let seen = self.now.max(thread.latest_run_completed_at.unwrap_or(0));
        let at = chrono::DateTime::from_timestamp_millis(seen).unwrap_or_default();
        let at = at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let visit = json!({ "type": "thread.visit", "threadId": id, "visitedAt": at, "opened": true });
        self.command("The thread was not marked as read", visit);
        let Some(thread) = self.shell.threads.get_mut(&id) else { return };
        thread.last_visited_at = Some(seen);
        if was_done && thread.is_archived() && !self.is_side {
            self.undo.add(Done::Read(id), self.now);
            // Nobody pressed a key for this, so Ctrl+Z stays with words that are being written.
            self.undo.has_key = self.area == Area::Chat && !self.has_text();
        }
    }

    /// Puts a thread back among those that the person has not read, also out of Archive.
    pub fn mark_unread(&mut self, id: &str) {
        let Some(thread) = self.shell.threads.get_mut(id) else { return };
        let (done, settled) = (thread.latest_run_completed_at, thread.settled_at.is_some());
        thread.last_visited_at = done.map(|done| done - 1);
        if self.open.as_deref() == Some(id) {
            self.reading.kept = done;
        }
        self.undo.forget(id);
        if settled {
            self.set_settled(id, false);
        }
        let command = json!({ "type": "thread.mark-unread", "threadId": id });
        self.command("The thread was not marked as unread", command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::{Wire, window};
    use crate::model::Ending;

    /// The agent of `a` ends its reply, and it did what was asked.
    fn ends(app: &mut App) {
        let now = app.now;
        let thread = app.shell.threads.get_mut("a").unwrap();
        (thread.latest_run_id, thread.status) = (Some("r".into()), "completed".into());
        thread.latest_run_completed_at = Some(now);
        thread.ending = Some(Ending { run_id: "r".into(), kind: "done".into(), why: String::new() });
    }

    fn after(app: &mut App, milliseconds: i64, active: bool) -> Group {
        app.now += milliseconds;
        app.read_open(true, active);
        app.shell.threads["a"].group()
    }

    fn was_told(wire: &mut Wire, kind: &str) -> bool {
        wire.has_asked("orchestration.dispatchCommand", kind)
    }

    #[test]
    fn a_done_thread_is_read_after_ten_seconds_and_can_come_back() {
        let (mut app, mut wire) = window();
        app.show_thread("b");
        ends(&mut app);
        app.show_thread("a");
        assert_eq!(after(&mut app, 0, false), Group::Done);
        assert_eq!(after(&mut app, READ_AFTER - 1, false), Group::Done);
        // Away and back begins again.
        app.show_thread("b");
        app.read_open(true, true);
        app.show_thread("a");
        assert_eq!(after(&mut app, 1, false), Group::Done);
        assert_eq!(after(&mut app, READ_AFTER - 1, true), Group::Done);
        assert!(!was_told(&mut wire, "thread.visit"));
        assert_eq!(after(&mut app, 1, false), Group::Archive);
        assert!(was_told(&mut wire, "thread.visit") && app.undo.has_key);

        assert!(app.undo_last() && was_told(&mut wire, "thread.mark-unread"));
        assert_eq!(after(&mut app, 0, true), Group::Done);
        assert_eq!(after(&mut app, 10 * READ_AFTER, true), Group::Done, "it stays until it is opened again");
        app.show_thread("b");
        app.show_thread("a");
        after(&mut app, 0, false);
        assert_eq!(after(&mut app, READ_AFTER, false), Group::Archive);
    }

    #[test]
    fn a_reply_that_nobody_can_have_seen_is_not_read() {
        let (mut app, _wire) = window();
        after(&mut app, 0, true);
        ends(&mut app);
        assert_eq!(after(&mut app, 10 * READ_AFTER, false), Group::Done, "nobody is there");
        assert_eq!(after(&mut app, 0, true), Group::Done);
        app.read_open(false, false);
        assert_eq!(after(&mut app, READ_AFTER, true), Group::Done, "another program was in front");
        app.stored.set_draft("a", "and".into());
        assert_eq!(after(&mut app, READ_AFTER, true), Group::Done, "an answer is being written");
        app.stored.set_draft("a", String::new());
        after(&mut app, 0, true);
        assert_eq!(after(&mut app, READ_AFTER, true), Group::Archive);
    }

    #[test]
    fn what_waits_for_the_person_stays_when_it_was_read() {
        let (mut app, _wire) = window();
        ends(&mut app);
        app.shell.threads.get_mut("a").unwrap().ending.as_mut().unwrap().kind = "asks".into();
        after(&mut app, 0, true);
        assert_eq!(after(&mut app, READ_AFTER, true), Group::Input);
        assert!(!app.shell.threads["a"].is_unread() && app.undo.list(app.now).is_empty());
    }
}
