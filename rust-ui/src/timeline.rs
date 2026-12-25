//! The conversation: messages, the work between them and what asks for the person.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::client;
use crate::clock;
use crate::markdown::{self, Document};
use crate::minimap::Turn;
use crate::model::{Conversation, Item, Run};
use crate::pictures::Picture;
use crate::replies::{small_button, split_reference};
use crate::theme::{self, Icon, MUTED, TEXT, body, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The widest a conversation gets.
pub const COLUMN: f32 = 736.0;
/// A message of the person that is longer than this starts shortened.
fn picture_key(file: &Value) -> String {
    format!("attachment:{}", file["id"].as_str().unwrap_or_default())
}

const LONG: f32 = 206.0;
/// The answered reply at the top of a message, with the space below it.
const QUOTE: f32 = 42.4;

/// How wide the text of a row is.
fn text_width(row: &Row, width: f32) -> f32 {
    if matches!(row, Row::Person(_)) { (width * 0.8 - 24.0).floor() } else { width - 8.0 }
}

/// Where the conversation and the message box are in their part of the window.
pub fn column(area: Rect) -> (f32, f32) {
    let width = (area.width() - 97.0).clamp(200.0, COLUMN);
    (area.center().x - width / 2.0, width)
}

/// One line or block of the conversation. The numbers are places in the list of entries.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Person(usize),
    /// Work that is over, folded behind how long it took.
    Fold {
        run: String,
        label: String,
        open: bool,
        at: Option<i64>,
    },
    /// The run is still going on.
    Live {
        since: Option<i64>,
    },
    /// Several tool calls in one line.
    Group {
        key: String,
        items: Vec<usize>,
        open: bool,
    },
    /// One tool call, thought or note.
    Entry {
        item: usize,
        inset: bool,
    },
    /// What a tool call did, below its line.
    Detail(usize),
    Text(usize),
    /// Copy, fork and reply, with the time. Shows when the pointer is near.
    Foot {
        item: usize,
        stopped: bool,
    },
    Failure(usize),
    /// An agent asks whether it may go on.
    Approval,
    /// The agent works and has nothing else to show for it at the moment.
    Thinking,
    /// Messages that wait for their turn.
    Queue,
}

/// The text of an entry as it was laid out last.
#[derive(Default)]
struct Laid {
    version: u64,
    width: f32,
    height: f32,
    /// Only near the screen and while it grows. Further away its height is enough.
    document: Option<Document>,
}

/// How exactly the height of a row must be known.
#[derive(Clone, Copy, PartialEq)]
enum Measure {
    /// As it was the last time.
    Known,
    Exact,
    /// The row can be seen soon, so what was laid out stays.
    Near,
}

/// Texts far from the screen are laid out again for so long in each picture, after the window got another width.
const FAR_WORK: Duration = Duration::from_millis(4);

/// What the person opened, and what was laid out for the screen.
#[derive(Default)]
pub struct Timeline {
    pub opened: HashSet<String>,
    documents: HashMap<String, Laid>,
    /// Output of tools, by entry, once the server sent it.
    pub outputs: HashMap<String, Option<Value>>,
    /// Where the pointer was in the last picture, to show the buttons of that message.
    near: Option<usize>,
    /// An older page of the conversation that is on its way.
    older: Option<Older>,
    /// When older messages could not be loaded. They are asked for again when the person scrolls up, or
    /// after a new connection.
    pub older_failed: Option<i64>,
    /// How far the person scrolled and how high everything was in the last picture.
    offset: f32,
    total: f32,
    /// The messages of the person in the last picture, from the top of the conversation.
    pub turns: Vec<Turn>,
    /// The part of the conversation that was on the screen, from and to.
    pub seen: (f32, f32),
    /// An entry or a message to bring to the top in the next picture, by its id.
    pub goto: Option<String>,
    /// The end of the conversation was asked for.
    to_end: bool,
}

struct Older {
    /// Where the page ends. After a new start of the conversation it does not fit any more.
    cursor: String,
    answer: mpsc::Receiver<Result<Value, String>>,
}

impl Timeline {
    pub fn whole(&self) -> f32 {
        self.total
    }

    fn document(&self, id: &str) -> Option<&Document> {
        self.documents.get(id)?.document.as_ref()
    }
}

fn is_tool(item: &Item) -> bool {
    matches!(
        item.kind.as_str(),
        "command_execution" | "file_change" | "file_search" | "web_search" | "dynamic_tool" | "approval_request"
    ) || (item.kind == "user_input_request" && item.is_running())
}

/// Records that only the program needs.
fn is_shown(item: &Item) -> bool {
    match item.kind.as_str() {
        "checkpoint" | "run_interrupt_request" | "handoff" => false,
        // The card of the request says it, with the buttons.
        "approval_request" => !item.is_running(),
        "assistant_message" | "reasoning" => !item.text.trim().is_empty(),
        "command_execution" => !(item.field("input") == "Preparing workspace" && item.status == "completed"),
        _ => true,
    }
}

/// The lines of a conversation, from its entries and what the person opened.
pub fn rows(open: &Conversation, opened: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    let shown: Vec<usize> = (0..open.items.len())
        .filter(|place| is_shown(&open.items[*place]) && !open.is_taken_back(&open.items[*place]))
        .collect();
    let newest = open.runs.values().filter(|run| run.status != "queued").max_by_key(|run| run.ordinal);
    let mut at = 0;
    while at < shown.len() {
        let run = open.items[shown[at]].run_id.clone();
        let mut end = at + 1;
        while end < shown.len() && open.items[shown[end]].run_id == run {
            end += 1;
        }
        let entries = &shown[at..end];
        let old = run.as_ref().filter(|id| !open.runs.contains_key(*id)).and_then(|id| old_run(open, id, entries));
        let run = run.and_then(|id| open.runs.get(&id)).or(old.as_ref());
        turn(open, run, newest, entries, opened, &mut rows);
        at = end;
    }
    if open.open_request().is_some_and(|request| request.kind != "user_input") {
        rows.push(Row::Approval);
    }
    if !open.queued().is_empty() {
        rows.push(Row::Queue);
    }
    rows
}

/// Older pages of a conversation come without their runs, so what is known of one is in its entries.
fn old_run(open: &Conversation, id: &str, entries: &[usize]) -> Option<Run> {
    let items = || entries.iter().map(|place| &open.items[*place]);
    if items().any(|item| item.is_running() || item.streaming) {
        return None;
    }
    Some(Run {
        id: id.to_owned(),
        status: "completed".into(),
        started_at: items().filter_map(|item| item.started_at).min(),
        completed_at: items().filter_map(|item| item.completed_at).max(),
        ..Run::default()
    })
}

fn turn(
    open: &Conversation,
    run: Option<&Run>,
    newest: Option<&Run>,
    entries: &[usize],
    opened: &HashSet<String>,
    rows: &mut Vec<Row>,
) {
    let item = |place: &usize| &open.items[*place];
    // A message that still waits for its turn is shown above the message box instead.
    if run.is_some_and(|run| run.status == "queued") {
        return;
    }
    let start = entries.iter().take_while(|place| item(place).kind == "user_message").count();
    rows.extend(entries[..start].iter().map(|place| Row::Person(*place)));
    let rest = &entries[start..];
    let answer = rest.iter().rposition(|place| item(place).kind == "assistant_message");
    let Some(run) = run else {
        work(open, rest, opened, false, rows);
        rows.extend(answer.map(|place| Row::Foot { item: rest[place], stopped: false }));
        return;
    };
    if run.is_live() {
        rows.push(Row::Live { since: run.started_at.or(run.requested_at) });
        work(open, rest, opened, false, rows);
        let busy = |place: &usize| {
            let item = item(place);
            item.streaming || (item.is_running() && item.kind != "user_message")
        };
        if !rest.iter().any(busy) && open.open_request().is_none() {
            rows.push(Row::Thinking);
        }
        return;
    }
    let stopped = rest.iter().any(|place| item(place).kind == "run_interrupt_result");
    let is_newest = newest.is_some_and(|newest| newest.id == run.id);
    // A stopped run stays open until a newer one starts.
    let folds = !(stopped && is_newest);
    let split = answer.unwrap_or(rest.len());
    let stays = |place: &usize| {
        matches!(item(place).kind.as_str(), "error" | "system_notice" | "run_interrupt_result" | "notification")
    };
    let hidden: Vec<usize> = rest[..split].iter().filter(|place| !stays(place)).copied().collect();
    if folds && !hidden.is_empty() {
        let took = match (run.started_at.or(run.requested_at), run.completed_at) {
            (Some(start), Some(end)) => clock::took(end - start),
            _ => String::new(),
        };
        // A turn that the end of the server cut off was not stopped by the person.
        let cut_off = hidden.len() < split && !stopped && run.status == "cancelled";
        let by_person = stopped || (matches!(run.status.as_str(), "interrupted" | "cancelled") && !cut_off);
        let label = match (by_person, took.is_empty()) {
            (true, false) => format!("You stopped after {took}"),
            (true, true) => "You stopped this response".into(),
            (false, false) => format!("Worked for {took}"),
            (false, true) => "Worked".into(),
        };
        let is_open = opened.contains(&run.id);
        rows.push(Row::Fold { run: run.id.clone(), label, open: is_open, at: run.requested_at });
        if is_open {
            work(open, &hidden, opened, false, rows);
        }
        let kept: Vec<usize> = rest[..split].iter().filter(|place| stays(place)).copied().collect();
        work(open, &kept, opened, false, rows);
        work(open, &rest[split..], opened, false, rows);
    } else {
        work(open, rest, opened, false, rows);
    }
    if let Some(place) = answer {
        rows.push(Row::Foot { item: rest[place], stopped });
    }
}

fn work(open: &Conversation, entries: &[usize], opened: &HashSet<String>, inset: bool, rows: &mut Vec<Row>) {
    let mut at = 0;
    while at < entries.len() {
        let place = entries[at];
        let item = &open.items[place];
        if is_tool(item) {
            let mut end = at + 1;
            while end < entries.len() && is_tool(&open.items[entries[end]]) {
                end += 1;
            }
            let calls = &entries[at..end];
            at = end;
            // The last call of a running reply stands alone, so that it can be followed.
            let running = calls.iter().rposition(|place| open.items[*place].is_running());
            if calls.len() > 1 && running.is_none() {
                let key = format!("group:{}", item.id);
                let is_open = opened.contains(&key);
                rows.push(Row::Group { key, items: calls.to_vec(), open: is_open });
                if is_open {
                    calls.iter().for_each(|place| entry(open, *place, opened, true, rows));
                }
            } else {
                let shown = running.map_or(calls[0], |running| calls[running]);
                entry(open, shown, opened, inset, rows);
            }
            continue;
        }
        at += 1;
        match item.kind.as_str() {
            "assistant_message" => rows.push(Row::Text(place)),
            "user_message" => rows.push(Row::Person(place)),
            "error" => rows.push(Row::Failure(place)),
            _ => entry(open, place, opened, inset, rows),
        }
    }
}

fn entry(open: &Conversation, item: usize, opened: &HashSet<String>, inset: bool, rows: &mut Vec<Row>) {
    rows.push(Row::Entry { item, inset });
    if opened.contains(&open.items[item].id) {
        rows.push(Row::Detail(item));
    }
}

/// The path as the person knows it: from the folder of the project on.
fn short_path(path: &str, root: &str) -> String {
    let (path, root) = (path.replace('\\', "/"), root.replace('\\', "/"));
    let root = root.trim_end_matches('/');
    match path.strip_prefix(root).filter(|rest| !root.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("{}{rest}", root.rsplit('/').next().unwrap_or_default()),
        None => path,
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    line.replace("**", "").trim_start_matches(['#', ' ']).to_owned()
}

/// The words and the picture of one entry.
fn describe(item: &Item, root: &str) -> (Icon, String) {
    let status = |done: &str| match item.status.as_str() {
        "failed" => format!("Failed · {done}"),
        "declined" => format!("Declined · {done}"),
        "interrupted" | "cancelled" | "stopped" => format!("Stopped · {done}"),
        _ if item.is_running() => format!("Running · {done}"),
        _ => done.to_owned(),
    };
    let title = item.title.clone().unwrap_or_default();
    match item.kind.as_str() {
        "command_execution" => {
            let named = item.field("description");
            let text = if named.is_empty() { first_line(item.field("input")) } else { named.to_owned() };
            (icons::TERMINAL, status(if text.is_empty() { "Command" } else { &text }))
        }
        "file_change" => {
            let path = short_path(item.field("fileName"), root);
            let create = item.field("operation") == "create";
            let words = match (item.status.as_str(), create) {
                ("failed", true) => "Failed to create",
                ("failed", false) => "Failed to edit",
                ("declined", _) => "Declined ·",
                _ if item.is_running() => {
                    if create {
                        "Creating"
                    } else {
                        "Editing"
                    }
                }
                (_, true) => "Created",
                (_, false) => "Edited",
            };
            (icons::SQUARE_PEN, format!("{words} {path}"))
        }
        "file_search" => (icons::SEARCH, if title.is_empty() { "Searched files".into() } else { title }),
        "web_search" => (icons::GLOBE, if title.is_empty() { "Searched the web".into() } else { title }),
        "dynamic_tool" => {
            let name = item.field("toolName");
            let text = if !title.is_empty() {
                &title
            } else if name.is_empty() {
                "Tool call"
            } else {
                name
            };
            let icon = match name {
                "Read" => icons::EYE,
                "Grep" | "Glob" => icons::SEARCH,
                _ => icons::WRENCH,
            };
            (icon, status(text))
        }
        "subagent" => (icons::BOT, if title.is_empty() { "Subagent".into() } else { title }),
        "reasoning" => (icons::CLOCK, first_line(&item.text)),
        "todo_list" => {
            let steps = item.more.get("steps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let done = steps.iter().filter(|step| step["status"] == "completed").count();
            let current = steps.iter().find(|step| step["status"] != "completed");
            let current = current.and_then(|step| step["text"].as_str().or(step["step"].as_str()));
            let current = current.map(|text| format!(" · {text}")).unwrap_or_default();
            (icons::LIST_TODO, format!("Tasks {done}/{}{current}", steps.len()))
        }
        "approval_request" => (icons::MESSAGE_CIRCLE, "Approval requested".into()),
        "user_input_request" => {
            let question = item.more.get("questions").and_then(|questions| questions[0]["question"].as_str());
            let text = question.filter(|_| !item.is_running()).unwrap_or("Input requested");
            (icons::MESSAGE_CIRCLE, text.to_owned())
        }
        "run_interrupt_result" => (icons::CIRCLE_STOP, "Run interrupted".into()),
        "compaction" => (icons::ZAP, if item.is_running() { "Compacting context" } else { "Context compacted" }.into()),
        "system_notice" => (icons::CIRCLE_ALERT, first_line(item.field("message"))),
        "notification" => (icons::FACTORY, item.field("summary").to_owned()),
        "proposed_plan" => (icons::CHECK, "Proposed plan".into()),
        "fork" => (icons::GIT_FORK, "Thread forked".into()),
        "thread_created" => (icons::ZAP, "Thread created".into()),
        kind => (icons::ZAP, if title.is_empty() { kind.replace('_', " ") } else { title }),
    }
}

/// What the person answered, shown behind the question.
fn answer_of(item: &Item) -> Option<String> {
    let answers = item.more.get("questionAnswer")?.get("answers")?.as_object()?;
    let words = answers.values().map(|answer| match answer {
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
        one => one.as_str().unwrap_or_default().to_owned(),
    });
    Some(words.collect::<Vec<_>>().join(" · "))
}

/// Several tool calls in words, such as `Ran 2 commands and changed 1 file`.
fn summary(open: &Conversation, items: &[usize]) -> (Icon, String) {
    let mut counts: Vec<(&str, HashSet<String>)> = Vec::new();
    for place in items {
        let item = &open.items[*place];
        let mut one = item.id.clone();
        let action = match item.kind.as_str() {
            "approval_request" => continue,
            "command_execution" => "command",
            "file_change" => {
                one = item.field("fileName").to_owned();
                "edit"
            }
            "file_search" => "search",
            "web_search" => "web",
            _ => match item.field("toolName") {
                "Read" => "read",
                "Grep" | "Glob" => "search",
                _ => "tool",
            },
        };
        match counts.iter_mut().find(|(known, _)| *known == action) {
            Some((_, found)) => {
                found.insert(one);
            }
            None => counts.push((action, HashSet::from([one]))),
        }
    }
    let icon = match counts.as_slice() {
        [("command", _)] => icons::TERMINAL,
        [("edit", _)] => icons::SQUARE_PEN,
        [("search", _)] => icons::SEARCH,
        [("web", _)] => icons::GLOBE,
        [("read", _)] => icons::EYE,
        _ => icons::HAMMER,
    };
    // The two kinds that matter most are named, in the order they came.
    let rank = |action: &str| ["edit", "command", "web", "search", "read", "tool"].iter().position(|it| *it == action);
    let mut ranks: Vec<_> = counts.iter().map(|(action, _)| rank(action)).collect();
    ranks.sort();
    let limit = ranks.get(1).copied().flatten().unwrap_or(9);
    let (named, others): (Vec<_>, Vec<_>) = counts.iter().partition(|(action, _)| rank(action).unwrap_or(9) <= limit);
    let mut parts: Vec<String> = named
        .iter()
        .map(|(action, found)| {
            let count = found.len();
            let s = if count == 1 { "" } else { "s" };
            match *action {
                "command" => format!("Ran {count} command{s}"),
                "edit" => format!("Changed {count} file{s}"),
                "read" => format!("Read {count} file{s}"),
                "search" => format!("Searched code {count} time{s}"),
                "web" => format!("Searched the web {count} time{s}"),
                _ => format!("Used {count} tool{s}"),
            }
        })
        .collect();
    let rest: usize = others.iter().map(|(_, found)| found.len()).sum();
    if rest > 0 {
        parts.push(format!("Performed {rest} other action{}", if rest == 1 { "" } else { "s" }));
    }
    for part in parts.iter_mut().skip(1) {
        *part = part[..1].to_lowercase() + &part[1..];
    }
    let text = match parts.as_slice() {
        [] => "Used tools".into(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [first, middle @ .., last] => format!("{first}, {}, and {last}", middle.join(", ")),
    };
    (icon, text)
}

/// The space above a row, by what is before it.
fn space(before: Option<&Row>, row: &Row) -> f32 {
    let is_work = |row: &Row| matches!(row, Row::Group { .. } | Row::Entry { .. } | Row::Detail(_) | Row::Thinking);
    let Some(before) = before else { return 24.0 };
    match (before, row) {
        (Row::Person(_), Row::Fold { .. } | Row::Live { .. }) => 16.25,
        (Row::Person(_), _) | (_, Row::Person(_)) => 18.25,
        (Row::Fold { .. } | Row::Live { .. }, row) if is_work(row) => 6.72,
        (Row::Fold { .. } | Row::Live { .. }, _) => 8.25,
        (Row::Group { .. }, Row::Entry { inset: true, .. }) => -2.0,
        (before, row) if is_work(before) && is_work(row) => 0.0,
        (before, Row::Approval) if is_work(before) => 5.5,
        (Row::Entry { inset: true, .. }, _) => 7.5,
        (before, _) if is_work(before) => 9.5,
        (_, Row::Foot { .. }) => 6.0,
        (Row::Text(_), Row::Text(_)) => 16.0,
        _ => 10.7,
    }
}

impl App {
    /// The folder the open thread works in.
    pub fn root(&self) -> String {
        let thread = &self.conversation.thread;
        let project = self.shell.project(&thread.project_id).map(|project| project.workspace_root.clone());
        thread.worktree_path.clone().or(project).unwrap_or_default()
    }

    /// The conversation in `area`. Only what is visible is drawn.
    /// Asks for older messages when the person comes near the first one that is here, or looks for
    /// words in the whole thread. Gives whether an older page was added.
    fn load_older(&mut self, ui: &Ui, area: Rect) -> bool {
        if let Some(outcome) = self.timeline.older.as_ref().and_then(|older| older.answer.try_recv().ok()) {
            let asked = self.timeline.older.take().map(|older| older.cursor);
            match outcome {
                Ok(_) if asked != self.conversation.history => {}
                Ok(page) => {
                    self.conversation.add_older(page);
                    self.timeline.near = None;
                    return true;
                }
                Err(problem) => {
                    self.timeline.older_failed = Some(self.now);
                    self.say(format!("Older messages could not be loaded. {problem}"));
                }
            }
        }
        if self.timeline.older_failed.is_some_and(|at| self.now - at > 2_000)
            && ui.rect_contains_pointer(area)
            && ui.input(|input| input.smooth_scroll_delta().y > 0.0)
        {
            self.timeline.older_failed = None;
        }
        // Before the first picture nobody knows yet how far it is to the top.
        let near = self.timeline.total > 0.0 && self.timeline.offset < 1500.0;
        let wanted = near || self.find.is_some() || self.timeline.goto.is_some();
        let waits = self.timeline.older.is_some() || self.timeline.older_failed.is_some() || !self.conversation.loaded;
        if let (Some(cursor), Some(thread), true) = (&self.conversation.history, &self.open, wanted && !waits) {
            let cookie = self.stored.sessions.get(&self.address).cloned().unwrap_or_default();
            let path = format!("/api/orchestration/threads/{thread}/history?cursor={cursor}");
            let (address, ctx) = (self.address.clone(), self.ctx.clone());
            let (send, answer) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = send.send(client::get(&address, &cookie, &path));
                ctx.request_repaint();
            });
            self.timeline.older = Some(Older { cursor: cursor.clone(), answer });
        }
        false
    }

    pub fn timeline(&mut self, ui: &mut Ui, area: Rect) {
        let grew = self.load_older(ui, area);
        let rows = rows(&self.conversation, &self.timeline.opened);
        let (left, width) = column(area);
        let id = self.open.clone().unwrap_or_default();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let mut sizes = Vec::with_capacity(rows.len());
        for (place, row) in rows.iter().enumerate() {
            let gap = space(place.checked_sub(1).map(|before| &rows[before]), row);
            sizes.push((gap, self.height(&mut inside, row, width, Measure::Known)));
        }
        let before: f32 = sizes.iter().map(|(gap, height)| gap + height).sum();
        let moved = if grew { before - self.timeline.total } else { 0.0 };
        let offset = self.timeline.offset + moved;
        // A conversation that comes to the screen, or grows at its top, is measured at once.
        let whole = grew || self.timeline.total == 0.0;
        let shift = self.measure(&mut inside, &rows, &mut sizes, width, (offset, area.height()), whole);
        let at_end = self.timeline.seen.1 >= self.timeline.total + 42.0;
        let total: f32 = sizes.iter().map(|(gap, height)| gap + height).sum();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("conversation", &id))
            .auto_shrink(false)
            .stick_to_bottom(true)
            // A slow move would end in the wrong place when older messages arrive meanwhile.
            .animated(false);
        if grew || (shift != 0.0 && !at_end) {
            // What the person reads stays where it is.
            scroll = scroll.vertical_scroll_offset(offset + shift);
        }
        self.timeline.total = total;
        self.timeline.turns.clear();
        let goto = self.timeline.goto.take();
        let mut arrived = goto.is_none();
        let shown = scroll.show_viewport(&mut inside, |ui, _| {
            let top = ui.max_rect().top();
            let mut y = top;
            let mut near = None;
            let mut message = None;
            for (place, row) in rows.iter().enumerate() {
                let (gap, height) = sizes[place];
                y += gap;
                let rect = Rect::from_min_size(pos2(left, y), vec2(width, height));
                match row {
                    Row::Person(item) => message = Some(*item),
                    Row::Text(item) => message = Some(*item),
                    _ => {}
                }
                if ui.rect_contains_pointer(rect.expand2(vec2(0.0, gap.max(0.0)))) {
                    near = match row {
                        Row::Foot { item, .. } | Row::Person(item) | Row::Text(item) => Some(*item),
                        _ => message,
                    };
                }
                if let Row::Person(item) = row {
                    self.timeline.turns.push(Turn { item: *item, top: y - top });
                }
                if let Row::Person(item) | Row::Text(item) = row {
                    let entry = &self.conversation.items[*item];
                    if goto.as_ref().is_some_and(|id| entry.id == *id || entry.message_id.as_ref() == Some(id)) {
                        ui.scroll_to_rect(rect.with_min_y(rect.top() - 24.0), Some(egui::Align::TOP));
                        arrived = true;
                    }
                    if self.find.as_mut().is_some_and(|find| {
                        find.wanted.take_if(|it| *it == self.conversation.items[*item].id).is_some()
                    }) {
                        ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    }
                    if self.is_match(*item) {
                        let mark =
                            Rect::from_min_max(rect.min - vec2(8.0, 0.0), pos2(rect.left() - 5.0, rect.bottom()));
                        theme::fill(ui.painter(), mark, 1.0, theme::WARNING);
                    }
                }
                if ui.is_rect_visible(rect) {
                    self.status.drawn.messages |= matches!(row, Row::Person(_) | Row::Text(_));
                    self.draw(ui, row, rect);
                }
                y += height;
            }
            self.timeline.near = near;
            if std::mem::take(&mut self.timeline.to_end) {
                let end = pos2(left, y + 43.0);
                ui.scroll_to_rect(Rect::from_min_max(end - vec2(0.0, 1.0), end), Some(egui::Align::Max));
            }
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, y + 43.0)), Sense::hover());
        });
        self.timeline.offset = shown.state.clamped_offset().y;
        self.timeline.seen = (self.timeline.offset, self.timeline.offset + area.height());
        if total + 43.0 - self.timeline.seen.1 > 40.0 {
            self.scroll_to_end(&mut inside, area);
        }
        // It may be further up, in a part that is still to be loaded.
        let may_come =
            !self.conversation.loaded || (self.conversation.history.is_some() && self.timeline.older_failed.is_none());
        if !arrived && may_come {
            self.timeline.goto = goto;
        }
        if self.timeline.older.is_some() && self.timeline.offset < 60.0 {
            let text = xs(MUTED).lay(ui.painter(), "Loading older messages…", 200.0);
            ui.painter().galley(pos2(area.center().x - text.size().x / 2.0, area.top() + 4.0), text, MUTED);
        }
        if !self.conversation.loaded && self.open.is_some() {
            let text = sm(MUTED).lay(ui.painter(), "Loading…", 200.0);
            ui.painter().galley(area.center() - text.size() / 2.0, text, MUTED);
        }
    }

    /// Measures the rows near the screen, and the others as time allows. `seen` is where the screen begins and
    /// how high it is. Gives how much higher everything above the screen got.
    fn measure(
        &mut self,
        ui: &mut Ui,
        rows: &[Row],
        sizes: &mut [(f32, f32)],
        width: f32,
        seen: (f32, f32),
        whole: bool,
    ) -> f32 {
        let (offset, room) = seen;
        let end = Instant::now() + FAR_WORK;
        let (mut y, mut shift, mut later) = (0.0, 0.0, false);
        for (row, (gap, height)) in rows.iter().zip(sizes) {
            let top = y + *gap;
            let known = *height;
            y = top + known;
            if !matches!(row, Row::Person(_) | Row::Text(_)) {
                continue;
            }
            let near = y > offset - room && top < offset + room * 2.0;
            let wraps_anew = self.is_wrapped_for_another(row, width);
            if near || whole || self.is_measured(row, width) || Instant::now() < end {
                *height = self.height(ui, row, width, if near { Measure::Near } else { Measure::Exact });
            } else {
                later = true;
            }
            // Of the row at the upper edge only the hidden part moves what is read, and one that grows does so
            // at its end.
            let hidden = if y <= offset {
                1.0
            } else if wraps_anew && known > 0.0 {
                ((offset - top) / known).clamp(0.0, 1.0)
            } else {
                0.0
            };
            shift += (*height - known) * hidden;
        }
        if later {
            ui.ctx().request_repaint();
        }
        shift
    }

    fn is_wrapped_for_another(&self, row: &Row, width: f32) -> bool {
        let (Row::Person(item) | Row::Text(item)) = row else { return false };
        let laid = self.timeline.documents.get(&self.conversation.items[*item].id);
        laid.is_some_and(|laid| laid.version > 0 && laid.width != text_width(row, width))
    }

    fn is_measured(&self, row: &Row, width: f32) -> bool {
        let (Row::Person(item) | Row::Text(item)) = row else { return true };
        let entry = &self.conversation.items[*item];
        let width = text_width(row, width);
        self.timeline.documents.get(&entry.id).is_some_and(|laid| laid.version == entry.version && laid.width == width)
    }

    fn scroll_to_end(&mut self, ui: &mut Ui, area: Rect) {
        let words = xs(TEXT).weight(500.0).lay(ui.painter(), "Scroll to end", 120.0);
        let size = vec2(words.size().x + 32.0, 24.0);
        let place = Rect::from_min_size(pos2(area.center().x - size.x / 2.0, area.bottom() - 42.0), size);
        let response = ui.interact(place, ui.scope_id().with("to the end"), Sense::click());
        let fill = if response.hovered() { theme::HOVER } else { theme::CANVAS };
        theme::fill(ui.painter(), place, 12.0, tint(fill, if response.hovered() { 1.0 } else { 0.8 }));
        theme::outline(ui.painter(), place, 12.0, tint(rgb(0x1c1c2a), 0.6));
        icons::CHEVRON_DOWN.at(ui.painter(), place.min + vec2(6.0, 5.0), 14.0, MUTED);
        ui.painter().galley(place.min + vec2(24.0, 4.0), words, TEXT);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.timeline.to_end = true;
            ui.ctx().request_repaint();
        }
    }

    /// Lays a text out if it changed since the last time, and gives its height.
    fn document(&mut self, ui: &Ui, item: usize, width: f32, measure: Measure) -> f32 {
        let entry = &self.conversation.items[item];
        let laid = self.timeline.documents.entry(entry.id.clone()).or_default();
        let fits = laid.version == entry.version && laid.width == width;
        if measure == Measure::Known || (fits && (measure == Measure::Exact || laid.document.is_some())) {
            // The next picture shows a growing text again, and lays out only its end then.
            if measure == Measure::Exact && !entry.streaming {
                laid.document = None;
            }
            return laid.height;
        }
        let mut document = laid.document.take().unwrap_or_default();
        let text = if entry.kind == "user_message" { split_reference(&entry.text).1 } else { &entry.text };
        document.keep_tags = entry.kind == "user_message";
        document.update(ui.painter(), text, width);
        let height = document.height;
        let document = (measure == Measure::Near || entry.streaming).then_some(document);
        *laid = Laid { version: entry.version, width, height, document };
        height
    }

    fn height(&mut self, ui: &mut Ui, row: &Row, width: f32, measure: Measure) -> f32 {
        match row {
            Row::Person(item) => {
                let text = self.document(ui, *item, text_width(row, width), measure);
                let quote = if split_reference(&self.conversation.items[*item].text).0.is_some() { QUOTE } else { 0.0 };
                let opened = self.timeline.opened.contains(&self.conversation.items[*item].id);
                let shown = if text > LONG && !opened { LONG } else { text };
                let media = self.media(*item, width).1;
                if media > 0.0 && self.conversation.items[*item].text.trim().is_empty() {
                    return media + 28.0;
                }
                shown + 24.0 + 28.0 + media + quote
            }
            Row::Fold { .. } => 35.75,
            Row::Live { .. } => 37.0,
            Row::Group { .. } | Row::Entry { .. } | Row::Thinking => 28.0,
            Row::Detail(item) => self.detail_text(ui, *item, width).size().y + 24.0,
            Row::Text(item) => self.document(ui, *item, text_width(row, width), measure),
            Row::Foot { .. } => 24.0,
            Row::Approval => self.approval_card(ui, pos2(0.0, 0.0), width, false),
            Row::Queue => self.queue(ui, pos2(0.0, 0.0), width, false),
            Row::Failure(item) => 28.0 + self.failure_text(ui, *item, width).size().y,
        }
    }

    /// The pictures and the other files of a message.
    fn files_of(&self, item: usize) -> [Vec<Value>; 2] {
        let files = self.conversation.items[item].more.get("attachments").and_then(Value::as_array);
        let (pictures, others) = files.into_iter().flatten().cloned().partition(|file| file["type"] == "image");
        [pictures, others]
    }

    /// The size of a picture that a message has alone: its own shape, at most 192 high.
    fn lone_picture(&self, file: &Value, most: f32) -> Vec2 {
        let size = match self.pictures.get(&picture_key(file)) {
            Some(Picture::Ready(texture)) => texture.resolution_vec2(),
            _ => vec2(256.0, 192.0),
        };
        size * (192.0 / size.y).min(most / size.x).min(1.0)
    }

    /// Where the pictures and files over the text of a message go, from its upper right corner.
    fn media(&self, item: usize, width: f32) -> (Vec<(Value, Rect)>, f32) {
        let most = (width * 0.8).floor();
        let [pictures, others] = self.files_of(item);
        let mut places = Vec::new();
        let mut y = 0.0;
        if let [one] = pictures.as_slice() {
            let size = self.lone_picture(one, most);
            places.push((one.clone(), Rect::from_min_size(pos2(-size.x, 0.0), size)));
            y = size.y + 4.0;
        } else if !pictures.is_empty() {
            let whole = most.min(320.0);
            let (count, half) = (pictures.len(), (whole - 1.0) / 2.0);
            for (place, file) in pictures.into_iter().enumerate() {
                let (row, column) = (place / 2, place % 2);
                let rect = match (count, place) {
                    (2, _) => (column as f32 * (half + 1.0), 0.0, half, 192.0),
                    (3, 0) => (0.0, 0.0, (whole - 1.0) * 0.6, 192.0),
                    (3, _) => (whole * 0.6 + 0.4, (place - 1) as f32 * 96.5, (whole - 1.0) * 0.4, 95.5),
                    _ if place + 1 == count && column == 0 => (0.0, row as f32 * 97.0, whole, 96.0),
                    _ => (column as f32 * (half + 1.0), row as f32 * 97.0, half, 96.0),
                };
                let rect = Rect::from_min_size(pos2(rect.0 - whole, rect.1), vec2(rect.2, rect.3));
                y = f32::max(y, rect.bottom() + 4.0);
                places.push((file, rect));
            }
        }
        for file in others {
            let wide = most.min(320.0);
            places.push((file, Rect::from_min_size(pos2(-wide, y), vec2(wide, 40.0))));
            y += 44.0;
        }
        (places, y)
    }

    fn show_media(&mut self, ui: &mut Ui, corner: egui::Pos2, places: Vec<(Value, Rect)>) {
        for (file, place) in places {
            let place = place.translate(corner.to_vec2());
            let name = file["name"].as_str().unwrap_or("Attachment");
            if file["type"] != "image" {
                let painter = ui.painter();
                theme::fill(painter, place, 12.0, theme::MESSAGE);
                crate::file_icons::draw(painter, place.min + vec2(12.0, 12.0), 16.0, name);
                let size = file["fullSizeBytes"].as_u64().or(file["sizeBytes"].as_u64()).unwrap_or(0);
                let size = xs(rgb(0xb3cae0)).lay(painter, &crate::attach::size_name(size), 90.0);
                let room = place.width() - 60.0 - size.size().x;
                painter.galley(pos2(place.right() - 12.0 - size.size().x, place.top() + 12.0), size, TEXT);
                sm(TEXT).within(painter, place.min + vec2(36.0, 10.0), name, room);
                continue;
            }
            let key = picture_key(&file);
            let resource = json!({ "_tag": "attachment", "attachmentId": file["id"] });
            self.load_picture(key.clone(), resource);
            crate::attach::thumbnail(ui, place, 16.0, self.pictures.get(&key));
            theme::outline(ui.painter(), place, 16.0, tint(TEXT, 0.08));
            let response = ui.interact(place, ui.scope_id().with(&key), Sense::click());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name).clicked() {
                self.enlarged = Some((key, false));
            }
        }
    }

    fn failure_text(&self, ui: &Ui, item: usize, width: f32) -> std::sync::Arc<egui::Galley> {
        let failure = self.conversation.items[item].more.get("failure");
        let text = failure.and_then(|failure| failure["message"].as_str()).unwrap_or("The agent gave no reason.");
        body(TEXT).wrap(ui.painter(), text, width - 48.0)
    }

    /// What is known about a tool call: its command or input, and what came out.
    fn detail_text(&mut self, ui: &Ui, item: usize, width: f32) -> std::sync::Arc<egui::Galley> {
        let entry = &self.conversation.items[item];
        let mut text = match entry.kind.as_str() {
            "command_execution" => format!("$ {}", entry.field("input")),
            "reasoning" => entry.text.clone(),
            "todo_list" => {
                let steps = entry.more.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
                let lines = steps.iter().map(|step| {
                    let sign = match step["status"].as_str() {
                        Some("completed") => "✓",
                        Some("in_progress") => "→",
                        _ => "·",
                    };
                    format!("{sign} {}", step["text"].as_str().or(step["step"].as_str()).unwrap_or_default())
                });
                lines.collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
        };
        let id = entry.id.clone();
        let has_more = is_tool(entry);
        if has_more && !self.timeline.outputs.contains_key(&id) {
            self.timeline.outputs.insert(id.clone(), None);
            self.ask_for_item(&id);
        }
        match self.timeline.outputs.get(&id) {
            Some(Some(full)) => {
                let output = ["output", "aggregatedOutput", "diff", "patch", "result", "input"].iter().find_map(
                    |name| match full.get(*name)? {
                        Value::String(text) if *name != "input" || text != entry_input(full) => Some(text.clone()),
                        Value::Null | Value::String(_) => None,
                        other => serde_json::to_string_pretty(other).ok(),
                    },
                );
                let output = output.unwrap_or_else(|| "No output".into());
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                // More than this is read in a file or a terminal, not here.
                text.push_str(output.char_indices().nth(20_000).map_or(output.as_str(), |(end, _)| &output[..end]));
            }
            Some(None) if has_more => text.push_str("\n\nLoading…"),
            _ => {}
        }
        sm(TEXT).size(12.0, 18.0).mono().wrap(ui.painter(), text.trim_end(), width - 60.0)
    }

    fn draw(&mut self, ui: &mut Ui, row: &Row, rect: Rect) {
        let painter = ui.painter().clone();
        match row {
            Row::Person(item) => self.person(ui, *item, rect),
            Row::Fold { run, label, open, at } => {
                let response = ui.interact(rect, ui.scope_id().with(("fold", run)), Sense::click());
                let color = if response.hovered() { TEXT } else { MUTED };
                let end = body(color).at(&painter, rect.min + vec2(4.0, 4.0), label);
                let arrow = if *open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
                arrow.at(&painter, rect.min + vec2(8.0 + end, 8.4), 14.0, color);
                if response.hovered() {
                    self.time_at_end(&painter, rect, *at, 7.4);
                }
                theme::rule(&painter, rect.left(), rect.right(), rect.bottom() - 1.0, tint(rgb(0x1c1c2a), 0.6));
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.toggle(run);
                }
            }
            Row::Live { since } => {
                let took = since.map_or("0s".into(), |since| clock::took((self.now - since).max(0) / 1000 * 1000));
                let took = if took == "1ms" { "0s".into() } else { took };
                body(MUTED).at(&painter, rect.min + vec2(4.0, 4.0), &format!("Working for {took}"));
                theme::rule(&painter, rect.left(), rect.right(), rect.bottom() - 1.0, tint(rgb(0x1c1c2a), 0.6));
            }
            Row::Group { key, items, .. } => {
                let (icon, text) = summary(&self.conversation, items);
                let at = self.conversation.items[items[0]].started_at;
                if self.work_line(ui, rect, key, icon, &text, None, at, false, false) {
                    self.toggle(key);
                }
            }
            Row::Entry { item, inset } => {
                let entry = &self.conversation.items[*item];
                let (icon, text) = describe(entry, &self.root());
                let answer = match entry.kind.as_str() {
                    "user_input_request" => answer_of(entry),
                    "run_interrupt_result" => Some(entry.field("message").to_owned()),
                    _ => None,
                };
                let (id, at, live) = (entry.id.clone(), entry.started_at, entry.is_running());
                let rect = if *inset { rect.with_min_x(rect.left() + 16.0) } else { rect };
                if self.work_line(ui, rect, &id, icon, &text, answer.as_deref(), at, true, live) {
                    self.toggle(&id);
                }
            }
            Row::Thinking => {
                self.work_line(ui, rect, "thinking", icons::CLOCK, "Thinking", None, None, false, true);
            }
            Row::Detail(item) => {
                let galley = self.detail_text(ui, *item, rect.width());
                let place = Rect::from_min_max(rect.min + vec2(28.0, 0.0), rect.max - vec2(6.0, 6.0));
                theme::fill(&painter, place, 8.0, theme::SURFACE);
                theme::outline(&painter, place, 8.0, theme::BORDER);
                let id = ui.scope_id().with(("detail", *item));
                markdown::text(ui, place.min + vec2(12.0, 9.0), &galley, &[], id);
            }
            Row::Text(item) => {
                // After a jump it can be one that was not near before.
                self.document(ui, *item, text_width(row, rect.width()), Measure::Near);
                let entry = &self.conversation.items[*item];
                if let Some(document) = self.timeline.document(&entry.id) {
                    document.show(ui, rect.min + vec2(4.0, 0.0), ui.scope_id().with(&entry.id));
                }
            }
            Row::Approval => {
                self.approval_card(ui, rect.min, rect.width(), true);
            }
            Row::Queue => {
                self.queue(ui, rect.min, rect.width(), true);
            }
            Row::Foot { item, stopped } => self.foot(ui, *item, *stopped, rect),
            Row::Failure(item) => {
                icons::CIRCLE_ALERT.at(&painter, rect.min + vec2(6.0, 3.0), 16.0, theme::ERROR_TEXT);
                body(theme::ERROR_TEXT).weight(500.0).at(&painter, rect.min + vec2(32.0, 0.0), "Provider error");
                self.time_at_end(&painter, rect, self.conversation.items[*item].started_at, 0.0);
                let text = self.failure_text(ui, *item, rect.width());
                let id = ui.scope_id().with(("failure", *item));
                markdown::text(ui, rect.min + vec2(32.0, 27.0), &text, &[], id);
            }
        }
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.timeline.opened.remove(key) {
            self.timeline.opened.insert(key.to_owned());
        }
    }

    fn time_at_end(&self, painter: &egui::Painter, rect: Rect, at: Option<i64>, down: f32) {
        let Some(at) = at else { return };
        let text = xs(MUTED).lay(painter, &clock::stamp(at, self.now), 200.0);
        painter.galley(pos2(rect.right() - 6.0 - text.size().x, rect.top() + down), text, MUTED);
    }

    /// One line of work. Gives whether the person clicked it.
    #[allow(clippy::too_many_arguments)]
    fn work_line(
        &self,
        ui: &mut Ui,
        rect: Rect,
        key: &str,
        icon: Icon,
        text: &str,
        answer: Option<&str>,
        at: Option<i64>,
        arrow: bool,
        live: bool,
    ) -> bool {
        let response = ui.interact(rect, ui.scope_id().with(("work", key)), Sense::click());
        let painter = ui.painter();
        let color = match icon {
            icons::CIRCLE_ALERT => theme::WARNING_TEXT,
            icons::FACTORY => TEXT,
            _ if response.hovered() => TEXT,
            _ => MUTED,
        };
        icon.at(
            painter,
            rect.min + vec2(6.0, 5.6),
            16.0,
            tint(color, if icon == icons::CIRCLE_ALERT { 1.0 } else { 0.7 }),
        );
        let line = rect.min + vec2(32.0, 2.6);
        let weight = if icon == icons::CIRCLE_ALERT { 500.0 } else { 400.0 };
        let words = body(color).weight(weight).lay(painter, text, rect.width() - 130.0);
        let end = words.size().x;
        painter.galley(line, words.clone(), color);
        // A thought can be opened, which its words alone do not tell.
        if arrow && icon == icons::CLOCK {
            icons::CHEVRON_RIGHT.draw(painter, line + vec2(end + 14.0, 12.0), 14.0, color);
        }
        if live && ui.is_rect_visible(rect) {
            crate::light::over(ui, line, &words, TEXT);
        }
        if let Some(answer) = answer {
            let room = rect.width() - 140.0 - end;
            body(if icon == icons::CIRCLE_STOP { tint(MUTED, 0.7) } else { TEXT }).within(
                painter,
                line + vec2(end + 6.0, 0.0),
                answer,
                room.max(20.0),
            );
        }
        if response.hovered() {
            let end = if arrow { rect.with_max_x(rect.right() - 20.0) } else { rect };
            self.time_at_end(painter, end, at, 5.6);
            if arrow {
                icons::CHEVRON_RIGHT.at(painter, pos2(rect.right() - 16.0, rect.top() + 7.6), 12.0, tint(MUTED, 0.7));
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn person(&mut self, ui: &mut Ui, item: usize, rect: Rect) {
        let most = text_width(&Row::Person(item), rect.width());
        self.document(ui, item, most, Measure::Near);
        let entry = &self.conversation.items[item];
        let (id, at) = (entry.id.clone(), entry.started_at);
        let painter = ui.painter().clone();
        let Some(document) = self.timeline.document(&id) else { return };
        let opened = self.timeline.opened.contains(&id);
        let long = document.height > LONG;
        let height = if long && !opened { LONG } else { document.height };
        let quote = split_reference(&entry.text).0.map(str::to_owned);
        let words = quote.as_ref().map(|label| (sm(MUTED).lay(&painter, label, most - 20.0).size().x + 20.0).ceil());
        let width = document.natural_width().max(words.unwrap_or(0.0)).min(most) + 24.0;
        let width = if long { most + 24.0 } else { width };
        let quoted = if quote.is_some() { QUOTE } else { 0.0 };
        let (places, media) = self.media(item, rect.width());
        let bubble =
            Rect::from_min_size(pos2(rect.right() - width, rect.top() + media), vec2(width, height + quoted + 24.0));
        let silent = media > 0.0 && entry.text.trim().is_empty();
        let bubble = if silent { bubble.with_max_y(bubble.top() - 4.0) } else { bubble };
        theme::fill(&painter, bubble, 16.0, if silent { Color32::TRANSPARENT } else { theme::MESSAGE });
        let corner = bubble.min + vec2(12.0, 12.0 + quoted);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(bubble));
        let text = if long && !opened { height - 20.0 } else { height };
        inside.shrink_clip_rect(Rect::from_min_size(bubble.min, vec2(width, text + quoted + 14.0)));
        document.show(&mut inside, corner, ui.scope_id().with(&id));
        self.show_media(ui, rect.right_top(), places);
        if let Some(label) = quote {
            let place = Rect::from_min_size(bubble.min + vec2(12.0, 12.0), vec2(width - 24.0, 32.0));
            self.quote(ui, place, &label, item);
        }
        if long && !opened {
            // The last lines go over into the color of the bubble, so that the cut is no surprise.
            let end = bubble.top() + text + quoted + 14.0;
            let fade = Rect::from_min_max(pos2(bubble.left(), end - 28.0), pos2(bubble.right(), end));
            let mut mesh = egui::Mesh::default();
            for (corner, share) in
                [(fade.left_top(), 0.0), (fade.right_top(), 0.0), (fade.left_bottom(), 1.0), (fade.right_bottom(), 1.0)]
            {
                mesh.colored_vertex(corner, tint(theme::MESSAGE, share));
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            painter.add(mesh);
        }
        if long {
            let words = if opened { "Show less" } else { "Show full message" };
            let words = xs(rgb(0xb3cae0)).weight(500.0).lay(&painter, words, 200.0);
            let place = pos2(bubble.right() - 20.0 - words.size().x, bubble.top() + height + quoted - 2.0);
            let hit = Rect::from_min_size(place, words.size()).expand(4.0);
            painter.galley(place, words, TEXT);
            let response = ui.interact(hit, ui.scope_id().with(("long", &id)), Sense::click());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.toggle(&id);
            }
        }
        if self.timeline.near == Some(item) {
            let top = bubble.bottom() + 4.0;
            let copy = square(rect.right() - 28.0, top, 24.0);
            if icon_button(ui, copy, "Copy message", icons::COPY, 12.0, MUTED).clicked() {
                ui.copy_text(split_reference(&self.conversation.items[item].text).1.to_owned());
            }
            let mut end = rect.right() - 36.0;
            if self.can_rewind(item) {
                if small_button(ui, pos2(rect.right() - 54.0, top), "Edit from here", icons::PENCIL) {
                    self.ask_rewind(item);
                }
                end -= 26.0;
            }
            let text = xs(MUTED).lay(&painter, &at.map(|at| clock::stamp(at, self.now)).unwrap_or_default(), 200.0);
            painter.galley(pos2(end - text.size().x, top + 4.0), text, MUTED);
        }
    }

    /// A new thread that begins as a copy of this one up to that turn.
    pub fn fork_from(&mut self, run: &str) {
        let new = crate::app::new_id();
        let command = json!({
            "type": "thread.fork", "commandId": crate::app::new_id(), "createdBy": "user",
            "creationSource": "web", "sourceThreadId": self.open, "targetThreadId": new,
            "sourcePoint": { "type": "run", "runId": run },
        });
        self.ask("orchestration.dispatchCommand", command, Topic::Forked(new));
    }

    fn foot(&mut self, ui: &mut Ui, item: usize, stopped: bool, rect: Rect) {
        if self.timeline.near != Some(item) {
            return;
        }
        let painter = ui.painter().clone();
        let mut x = rect.left() + 4.0;
        if stopped {
            let text = sm(MUTED).size(10.0, 14.0).mono().lay(&painter, "interrupted", 100.0);
            let pill = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(text.size().x + 14.0, 20.0));
            theme::outline(&painter, pill, 10.0, theme::BORDER);
            painter.galley(pill.center() - text.size() / 2.0, text, MUTED);
            x += pill.width() + 8.0;
        }
        if icon_button(ui, square(x, rect.top(), 24.0), "Copy reply", icons::COPY, 12.0, MUTED).clicked() {
            ui.copy_text(self.conversation.items[item].text.clone());
        }
        x += 32.0;
        let run = self.conversation.items[item].run_id.clone();
        let ended = |run: &String| self.conversation.runs.get(run).is_none_or(|run| run.completed_at.is_some());
        if let Some(run) = run.filter(ended) {
            let fork = icon_button(ui, square(x, rect.top(), 24.0), "Fork", icons::GIT_FORK, 12.0, MUTED);
            if fork.on_hover_text("Fork from this response").clicked() {
                self.fork_from(&run);
            }
            x += 32.0;
        }
        let entry = &self.conversation.items[item];
        if !entry.streaming && entry.message_id.is_some() && !entry.text.trim().is_empty() {
            if small_button(ui, pos2(x, rect.top()), "Reply to this response", icons::REPLY) {
                self.reply_to(item);
            }
            x += 32.0;
        }
        let at = self.conversation.items[item].completed_at;
        xs(MUTED).at(&painter, pos2(x, rect.top() + 4.0), &at.map(|at| clock::stamp(at, self.now)).unwrap_or_default());
    }
}

fn entry_input(full: &Value) -> &str {
    full["input"].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conversation(status: &str, kinds: &[(&str, Value)]) -> Conversation {
        let items: Vec<_> = kinds
            .iter()
            .enumerate()
            .map(|(place, (kind, more))| {
                let mut item = json!({ "id": format!("i{place}"), "runId": "r", "ordinal": place, "type": kind, "status": "completed" });
                for (key, value) in more.as_object().unwrap() {
                    item[key] = value.clone();
                }
                item
            })
            .collect();
        let run = json!({ "id": "r", "ordinal": 1, "status": status, "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:00:01.500Z" });
        let mut open = Conversation::default();
        let projection =
            json!({ "thread": { "id": "t", "projectId": "p", "lineage": {} }, "runs": [run], "turnItems": items });
        let _ = open.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        open
    }

    fn tools(status: &str) -> Conversation {
        conversation(
            status,
            &[
                ("user_message", json!({ "text": "go" })),
                ("command_execution", json!({ "input": "Preparing workspace" })),
                ("reasoning", json!({ "text": "Think" })),
                ("command_execution", json!({ "input": "ls", "description": "Run a command" })),
                ("file_change", json!({ "fileName": "/w/app/a.txt", "operation": "create" })),
                ("assistant_message", json!({ "text": "Done" })),
                ("checkpoint", json!({})),
            ],
        )
    }

    #[test]
    fn a_long_conversation_keeps_its_place_and_only_what_is_near() {
        let (mut app, _wire) = crate::app::fake::window();
        let kinds: Vec<_> = (0..400)
            .map(|place| match place % 2 {
                0 => ("user_message", json!({ "text": format!("question {place}") })),
                _ => ("assistant_message", json!({ "text": "Some words that need rows. ".repeat(20 + place % 90) })),
            })
            .collect();
        app.conversation = conversation("running", &kinds);
        let ctx = app.ctx.clone();
        ctx.run_ui(egui::RawInput::default(), |ui| theme::install(ui.ctx())).textures_delta.clear();
        let draw = |app: &mut App, width: f32| {
            let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 800.0));
            let input = egui::RawInput { screen_rect: Some(area), ..egui::RawInput::default() };
            ctx.run_ui(input, |ui| app.timeline(ui, area)).textures_delta.clear();
        };
        let near = |app: &App| app.timeline.documents.values().filter(|laid| laid.document.is_some()).count();
        (0..3).for_each(|_| draw(&mut app, 1000.0));
        assert!(app.timeline.seen.1 > app.timeline.total, "It starts at its end.");
        assert!((2..30).contains(&near(&app)), "{}", near(&app));

        app.timeline.goto = Some("i200".into());
        (0..3).for_each(|_| draw(&mut app, 1000.0));
        let place = |app: &App| {
            let turn = app.timeline.turns.iter().find(|turn| turn.item == 200).unwrap();
            turn.top - app.timeline.seen.0
        };
        let before = place(&app);
        assert!((before - 24.0).abs() < 1.0, "{before}");
        let whole = app.timeline.total;
        for _ in 0..300 {
            draw(&mut app, 600.0);
            // The message above it is cut by the edge, and its last words move by a part of a line.
            assert!((place(&app) - before).abs() < 12.0, "{} instead of {before}", place(&app));
        }
        assert!(app.timeline.total > whole * 1.2, "The far rows are measured again too.");
        assert!((2..30).contains(&near(&app)), "{}", near(&app));
        let exact = app.timeline.total;
        app.timeline.documents.clear();
        app.timeline.total = 0.0;
        draw(&mut app, 600.0);
        assert!((app.timeline.total - exact).abs() < 1.0);
    }

    #[test]
    fn finished_work_folds_behind_its_time() {
        let open = tools("completed");
        let mut opened = HashSet::new();
        let closed = rows(&open, &opened);
        assert!(matches!(&closed[1], Row::Fold { label, open: false, .. } if label == "Worked for 1.5s"));
        assert_eq!(closed[2..], [Row::Text(5), Row::Foot { item: 5, stopped: false }]);
        opened.insert("r".into());
        let all = rows(&open, &opened);
        assert_eq!(all[2], Row::Entry { item: 2, inset: false });
        assert!(matches!(&all[3], Row::Group { items, .. } if items == &[3, 4]));
    }

    #[test]
    fn turns_of_older_pages_fold_too() {
        let mut open = tools("completed");
        open.runs.clear();
        for (place, item) in open.items.iter_mut().enumerate() {
            (item.started_at, item.completed_at) = (Some(place as i64 * 1000), Some(place as i64 * 1000 + 500));
        }
        let all = rows(&open, &HashSet::new());
        assert!(matches!(&all[1], Row::Fold { label, open: false, .. } if label == "Worked for 5.5s"), "{all:?}");
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn running_work_stays_open() {
        let all = rows(&tools("running"), &HashSet::new());
        assert!(matches!(all[1], Row::Live { .. }));
        assert_eq!((all.len(), all.last()), (6, Some(&Row::Thinking)));
        let kinds = [("user_message", json!({ "text": "go" })), ("command_execution", json!({ "status": "running" }))];
        assert!(!rows(&conversation("running", &kinds), &HashSet::new()).contains(&Row::Thinking));
    }

    #[test]
    fn work_is_told_in_the_words_of_the_web_app() {
        let open = tools("completed");
        assert_eq!(summary(&open, &[3, 4]).1, "Ran 1 command and changed 1 file");
        assert_eq!(describe(&open.items[4], "/w/app").1, "Created app/a.txt");
        assert_eq!(describe(&open.items[3], "").1, "Run a command");
        assert_eq!(short_path("C:\\w\\app\\src\\x.rs", "C:\\w\\app\\"), "app/src/x.rs");
    }
}
