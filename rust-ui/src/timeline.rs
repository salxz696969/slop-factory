//! The conversation: messages, the work between them and what asks for the person.

use crate::app::{App, Topic};
use crate::bar::{icon_button, icon_control, square};
use crate::client;
use crate::clock;
use crate::flow::{Flow, Now, Spot};
use crate::markdown::{self, Document};
use crate::minimap::Turn;
use crate::model::{Conversation, Item, Run};
use crate::motion;
use crate::peek::Keyed;
use crate::pictures::{Picture, SMALL};
use crate::reader::Hint;
use crate::replies::{small_button, split_reference};
use crate::safe;
use crate::spark::End;
use crate::theme::{self, Icon, body, icons, sm, tint, xs};
use crate::usage_report::is_report;
use crate::writing::{Writing, settled};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Ui, Vec2, epaint::ClippedShape, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

/// The widest a conversation gets.
pub const COLUMN: f32 = 736.0;
/// The space below the last row.
const END: f32 = 43.0;
/// Less while a reply is written, which has no buttons below it yet.
const LIVE_END: f32 = 32.0;

/// What the names of pictures in messages begin with, apart from those of files.
const ATTACHED: &str = "attachment:";
/// More pictures than this are trimmed by least recent use. One can take 16 MB.
const MOST_PICTURES: usize = crate::pictures::KEPT;

pub fn picture_key(file: &Value) -> String {
    format!("{ATTACHED}{}", file["id"].as_str().unwrap_or_default())
}

/// The name of a picture that a reply shows. Each reply has its own, because an agent often writes the same file again.
fn shown_key(reply: &str, path: &str) -> String {
    format!("{ATTACHED}{reply}/{path}")
}

/// The pictures in a reply that are files on this computer, each by its address with its path. One from the web
/// would tell its server that this was read.
fn pictures_of(text: &str, home: &str) -> Vec<(String, String)> {
    let files = Document::pictures_in(text).into_iter().filter_map(|address| {
        let (path, _) = crate::links::file_of(&address)?;
        let at_home = path.strip_prefix("~/").map(|rest| format!("{}/{rest}", home.replace('\\', "/")));
        let path = at_home.unwrap_or(path);
        (crate::viewers::is_picture(&path) && !path.starts_with("//")).then_some((address, path))
    });
    files.collect()
}

/// What a call of an agent looked at.
#[derive(Debug, PartialEq)]
enum Seen {
    /// The server kept this many pictures with the call.
    Kept(u64),
    /// Only the file is known.
    File(String),
}

fn seen(item: &Item) -> Option<Seen> {
    if item.kind != "dynamic_tool" {
        return None;
    }
    if let Some(count) = item.more.get("outputPictures").and_then(Value::as_u64).filter(|count| *count > 0) {
        return Some(Seen::Kept(count));
    }
    let name = item.field("toolName").to_ascii_lowercase();
    let reads = name.starts_with("read") || name.starts_with("view") || name == "imageview";
    if !reads || item.status != "completed" {
        return None;
    }
    let path = read_path(item)?;
    (crate::viewers::is_picture(path) && !path.starts_with("//") && !path.starts_with("\\\\"))
        .then(|| Seen::File(path.to_owned()))
}

fn read_path(item: &Item) -> Option<&str> {
    let input = item.more.get("input")?;
    ["file_path", "filePath", "path", "Path", "AbsolutePath"].iter().find_map(|name| input[*name].as_str())
}

/// What a tool gave back, with words in the place of its pictures. Those are shown by themselves.
pub fn without_pictures(full: &mut Value) {
    let output = &full["output"];
    let blocks = match (output, &output["content"]) {
        (Value::Array(blocks), _) | (_, Value::Array(blocks)) => blocks.as_slice(),
        _ => std::slice::from_ref(output),
    };
    if !blocks.iter().any(|block| block["type"] == "image") {
        return;
    }
    let words = blocks.iter().filter_map(|block| {
        let size = &block["file"]["dimensions"];
        match (block["type"] == "image", size["originalWidth"].as_u64(), size["originalHeight"].as_u64()) {
            (true, Some(wide), Some(high)) => Some(format!("{wide} × {high}")),
            (true, ..) => None,
            _ => block["text"].as_str().map(str::to_owned),
        }
    });
    let words = words.collect::<Vec<_>>().join("\n\n");
    full["output"] = if words.is_empty() { "Picture".into() } else { words.into() };
}

/// The size of a picture under a line of work, and the space between two.
const SEEN: Vec2 = vec2(96.0, 64.0);
const SEEN_GAP: f32 = 6.0;

/// A message of the person that is longer than this starts shortened.
const LONG: f32 = 206.0;
/// But only when opening it shows at least twice as much.
const FOLDS: f32 = 352.0;
/// The answered reply at the top of a message, with the space below it.
const QUOTE: f32 = 42.4;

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
    /// The run is still going on, below all that it did so far.
    Live {
        run: String,
        since: Option<i64>,
        /// What the agent is doing right now, across all providers.
        phase: &'static str,
        /// Optional live sub-line under the spinner: active todo, command, progress, or latest thought.
        detail: Option<String>,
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
    /// The pictures that these calls looked at, below their line.
    Seen {
        items: Vec<usize>,
        inset: bool,
    },
    /// What an opened entry holds, and whether that entry stands further in.
    Detail(usize, bool),
    Text(usize),
    /// Copy, fork and reply, with the time. Shows when the pointer is near.
    Foot {
        item: usize,
        stopped: bool,
    },
    Failure(usize),
    /// An agent asks whether it may go on.
    Approval,
    /// Messages that wait for their turn.
    Queue,
}

/// What the person opened, and what was laid out for the screen.
#[derive(Default)]
pub struct Timeline {
    /// Only the addresses are kept. Stepping to an offscreen photo loads it on demand.
    pub gallery: Vec<(String, Value)>,
    /// The pictures under lines of work that were drawn last, which stay loaded.
    strip: HashSet<String>,
    pub opened: HashSet<String>,
    /// The texts near the screen, each with its version and its width.
    documents: HashMap<String, (u64, f32, Document)>,
    /// The look that these have the colors of.
    look: u64,
    /// The pictures in replies as `pictures_of` found them, by the reply, each with the version of its text.
    shown: HashMap<String, (u64, Vec<(String, String)>)>,
    /// The files that replies name, in the same way.
    pub named: HashMap<String, (u64, Vec<String>)>,
    /// How high the messages and outputs were, or are thought to be until they come near the screen.
    heights: HashMap<String, f32>,
    /// Output of tools, by entry, once the server sent it.
    pub outputs: HashMap<String, Option<Value>>,
    /// Where the pointer was in the last picture, to show the buttons of that message.
    near: Option<usize>,
    /// An older page of the conversation that is on its way.
    older: Option<Older>,
    /// When the server could not give older messages. It is asked again after the person did something.
    pub older_failed: Option<i64>,
    /// The space below the last row.
    end: f32,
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
    /// The row that stays where it is, or none while the end is on the screen.
    pub place: Option<Place>,
    /// Something was opened or closed, so the rows stay where they are, also at the end.
    holds: bool,
    /// The conversation was drawn, so its place is known.
    placed: bool,
    /// The window is about to get another zoom: where the pointer will be, and by how much points grow.
    pivot: Option<(Option<f32>, f32)>,
    /// How many pixels a point had when the texts were laid out.
    dots: f32,
    /// How the rows move.
    flow: Flow,
    /// The end stayed on the screen in the last picture.
    followed: bool,
    /// The width of the rows in the last picture, and the size of the window.
    wide: (f32, Vec2),
    /// The person goes to another place until then.
    travels: f64,
    /// When this conversation, or another part of it, came to the screen as a whole, and how much showed at first.
    since: Option<(f64, f32)>,
    /// Gently lifts the first message into place when a new thread launches from the draft page.
    launch_lift: bool,
    /// What stood there before, where, since when, and since when it goes.
    old: Vec<ClippedShape>,
    old_area: Option<Rect>,
    old_since: (Option<f64>, Option<f64>),
    /// The replies that are written out, by entry, and whether that can be done now.
    writing: HashMap<String, Writing>,
    writes: bool,
    /// Where they were in the last picture.
    written: Vec<(String, Rect)>,
    /// Rows that could not be drawn, each with the version of its text. They are shown as plain text.
    broken: HashMap<(u8, String), u64>,
}

struct Older {
    /// Where the page ends. After a new start of the conversation it does not fit any more.
    cursor: String,
    answer: mpsc::Receiver<Result<Value, String>>,
}

/// A row, and how far its top is below the upper edge of the screen.
#[derive(Clone, Debug)]
pub struct Place {
    row: (u8, String),
    down: f32,
    /// After a zoom: this part of the row is this far below the upper edge instead, or below that of the window.
    at: Option<(f32, f32)>,
}

impl Timeline {
    /// Whether this reply is still being written out.
    pub fn writes_out(&self, id: &str) -> bool {
        self.writing.contains_key(id)
    }

    /// What is at the pointer, or in the middle without one, stays there when points become `growth` times as many.
    pub fn keep_at(&mut self, pointer: Option<Pos2>, growth: f32) {
        self.pivot = Some((pointer.map(|at| at.y), growth));
    }

    /// A conversation as the person left it.
    pub fn at(place: Option<Place>) -> Self {
        Timeline { place, ..Timeline::default() }
    }

    /// Marks the next first draw as a new thread launching from the draft page.
    pub fn launch_entrance(&mut self) {
        self.launch_lift = true;
    }

    /// Drops row motion state so real server row ids take over the optimistic ones without jumping.
    pub fn forget_flow(&mut self) {
        self.flow.forget();
    }

    /// Another conversation comes to the screen. What this one showed stays until that is there.
    pub fn replace(&mut self, mut next: Timeline) {
        next.old = if self.old.is_empty() { self.flow.take_shapes() } else { std::mem::take(&mut self.old) };
        next.old_area = self.old_area;
        *self = next;
    }

    /// The same conversation shows another part of itself.
    fn turn_over(&mut self, now: f64) {
        self.old = self.flow.take_shapes();
        (self.since, self.old_since) = (Some((now, 0.0)), (Some(now), Some(now)));
        self.flow.forget();
    }

    /// Paints what stood there before, until this conversation is there. Gives whether it still shows.
    pub fn paint_old(&mut self, ui: &Ui, area: Rect, loaded: bool) -> bool {
        /// So long the old one stays while the new one is loaded.
        const WAITS: f64 = 0.25;
        if self.old.is_empty() {
            return false;
        }
        let now = ui.input(|input| input.time);
        let came = *self.old_since.0.get_or_insert(now);
        if self.old_since.1.is_none() && (loaded || now - came > WAITS) {
            self.old_since.1 = Some(now);
        }
        let shown = self.old_since.1.map_or(1.0, |gone| 1.0 - motion::since(ui.ctx(), gone, motion::PAGE));
        if shown <= 0.0 || motion::still(ui.ctx()) || self.old_area.is_some_and(|old| old.left() != area.left()) {
            (self.old, self.old_since) = Default::default();
            return false;
        }
        ui.ctx().request_repaint();
        // Quicker than the new one comes, so that few words stand over each other.
        crate::flow::paint(ui, &self.old, 0.0, shown * shown, area.intersect(ui.clip_rect()));
        true
    }

    pub fn whole(&self) -> f32 {
        self.total
    }
}

impl Row {
    /// What tells this row from all others, also when the list of entries changes.
    fn name<'a>(&'a self, items: &'a [Item]) -> (u8, &'a str) {
        match self {
            Row::Person(item) | Row::Text(item) => (0, &items[*item].id),
            Row::Detail(item, _) => (1, &items[*item].id),
            Row::Failure(item) | Row::Entry { item, .. } => (2, &items[*item].id),
            Row::Foot { item, .. } => (3, &items[*item].id),
            Row::Fold { run, .. } => (4, run),
            Row::Group { key, .. } => (5, key),
            Row::Live { .. } => (6, ""),
            Row::Seen { items: calls, .. } => (8, &items[calls[0]].id),
            Row::Approval => (7, ""),
            Row::Queue => (9, ""),
        }
    }

    /// The entry whose text gives this row its height.
    fn varies(&self) -> Option<usize> {
        match self {
            Row::Person(item) | Row::Text(item) | Row::Detail(item, _) | Row::Failure(item) => Some(*item),
            _ => None,
        }
    }
}

fn key_of(row: &Row, items: &[Item]) -> u64 {
    egui::Id::unique(row.name(items)).value()
}

/// About how high a text is, without laying it out.
fn guess(text: &str, width: f32) -> f32 {
    let letters = (width / 7.0).max(1.0);
    text.lines().map(|line| if line.is_empty() { 10.0 } else { (line.len() as f32 / letters).ceil() * 23.0 }).sum()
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
        // The person took it back before the agent read it.
        "user_message" if item.status == "withdrawn" => false,
        // The card of the request says it, with the buttons.
        "approval_request" => !item.is_running(),
        "assistant_message" | "reasoning" => !item.text.trim().is_empty(),
        "command_execution" => !(item.field("input") == "Preparing workspace" && item.status == "completed"),
        _ => true,
    }
}

/// The answer to a question comes as a message too, and already stands behind the question.
fn repeats_answer(answered: &HashSet<&str>, item: &Item) -> bool {
    let request = item.message_id.as_deref().and_then(|id| id.strip_prefix("async-answer:"));
    request.is_some_and(|request| answered.contains(request))
}

fn is_answered(item: &Item) -> bool {
    item.more.get("questionAnswer").is_some_and(|answer| !answer.is_null())
}

/// The lines of a conversation, from its entries and what the person opened.
pub fn rows(open: &Conversation, opened: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    let answers = open.items.iter().filter(|item| is_answered(item));
    let answered: HashSet<&str> = answers.filter_map(|item| item.request_id.as_deref()).collect();
    let limit = open.limit();
    let shown: Vec<usize> = (0..open.items.len())
        .filter(|place| is_shown(&open.items[*place]) && !open.is_taken_back(&open.items[*place]))
        .filter(|place| !repeats_answer(&answered, &open.items[*place]))
        .filter(|place| limit.is_none_or(|limit| !open.repeats_limit(limit, &open.items[*place])))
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
    let live = run.is_some_and(Run::is_live);
    let waits = |place: &usize| live && crate::folds::is_unread(item(place));
    let start = entries.iter().take_while(|place| item(place).kind == "user_message" && !waits(place)).count();
    rows.extend(entries[..start].iter().map(|place| Row::Person(*place)));
    let rest = &entries[start..];
    let answer = rest.iter().rposition(|place| item(place).kind == "assistant_message");
    let Some(run) = run else {
        work(open, rest, opened, false, rows);
        rows.extend(answer.map(|place| Row::Foot { item: rest[place], stopped: false }));
        return;
    };
    if run.is_live() {
        // What the agent has not read yet stands at the end and does not part the work above.
        let (unread, read): (Vec<usize>, Vec<usize>) = rest.iter().partition(|place| waits(place));
        work(open, &read, opened, false, rows);
        let phase = live_phase(open, &read);
        let detail = live_detail(open, &read, opened, rows.last());
        rows.push(Row::Live { run: run.id.clone(), since: run.started_at.or(run.requested_at), phase, detail });
        rows.extend(unread.into_iter().map(Row::Person));
        return;
    }
    let stopped = rest.iter().any(|place| item(place).kind == "run_interrupt_result");
    let is_newest = newest.is_some_and(|newest| newest.id == run.id);
    // A stopped run stays open until a newer one starts.
    let folds = !(stopped && is_newest);
    let split = answer.unwrap_or(rest.len());
    let marks = |place: &usize| {
        let item = item(place);
        matches!(item.kind.as_str(), "error" | "system_notice" | "run_interrupt_result" | "notification")
            // What the person answered belongs to the conversation, not to the work.
            || is_answered(item)
    };
    let kept = crate::folds::kept(&rest.iter().map(item).collect::<Vec<_>>());
    let stays = |place: &usize| {
        let item = item(place);
        marks(place) || item.kind == "user_message" || kept.contains(item.id.as_str())
    };
    if folds && !rest[..split].iter().all(stays) {
        let took = match (run.started_at.or(run.requested_at), run.completed_at) {
            (Some(start), Some(end)) => clock::took(end - start),
            _ => String::new(),
        };
        // A turn that the end of the server cut off was not stopped by the person.
        let cut_off = rest[..split].iter().any(marks) && !stopped && run.status == "cancelled";
        let by_person = stopped || (matches!(run.status.as_str(), "interrupted" | "cancelled") && !cut_off);
        let label = match (by_person, took.is_empty()) {
            (true, false) => format!("You stopped after {took}"),
            (true, true) => "You stopped this response".into(),
            (false, false) => format!("Worked for {took}"),
            (false, true) => "Worked".into(),
        };
        // The work after each message of the person folds below it, by itself.
        let mut fold = Row::Fold { run: run.id.clone(), label, open: false, at: run.requested_at };
        let mut begin = 0;
        loop {
            let length = rest[begin..split].iter().position(|place| item(place).kind == "user_message");
            let end = length.map_or(split, |length| begin + length);
            let part = &rest[begin..end];
            let hides = !part.iter().all(stays);
            if let Row::Fold { run, open: is_open, .. } = &mut fold {
                *is_open = opened.contains(run) || opened.contains(ALL_FOLDS);
                let shown: Vec<usize> = part.iter().filter(|place| *is_open || stays(place)).copied().collect();
                if hides || begin == 0 {
                    rows.push(fold);
                }
                work(open, &shown, opened, false, rows);
            }
            if end == split {
                break;
            }
            begin = end + rest[end..].iter().take_while(|place| item(place).kind == "user_message").count();
            rows.extend(rest[end..begin].iter().map(|place| Row::Person(*place)));
            let last = item(&rest[begin - 1]);
            let after = rest[begin..].iter().take_while(|place| item(place).kind != "user_message");
            let done = after.filter_map(|place| item(place).completed_at).max();
            let label = match last.started_at.zip(done) {
                Some((from, to)) => format!("Continued for {}", clock::took(to - from)),
                None => "Continued".into(),
            };
            fold = Row::Fold { run: format!("{}:steer:{}", run.id, last.id), label, open: false, at: last.started_at };
        }
        work(open, &rest[split..], opened, false, rows);
    } else {
        work(open, rest, opened, false, rows);
    }
    if let Some(place) = answer.filter(|place| !is_report(item(&rest[*place]))) {
        rows.push(Row::Foot { item: rest[place], stopped });
    }
}

fn work(open: &Conversation, entries: &[usize], opened: &HashSet<String>, inset: bool, rows: &mut Vec<Row>) {
    let strip = |calls: &[usize], inset: bool, rows: &mut Vec<Row>| {
        let items: Vec<usize> = calls.iter().filter(|place| seen(&open.items[**place]).is_some()).copied().collect();
        if !items.is_empty() {
            rows.push(Row::Seen { items, inset });
        }
    };
    let mut at = 0;
    while at < entries.len() {
        let place = entries[at];
        let item = &open.items[place];
        let is_work = |place: &&usize| is_tool(&open.items[**place]) || open.items[**place].kind == "reasoning";
        let calls = &entries[at..at + entries[at..].iter().take_while(is_work).count()];
        // Thoughts between the calls belong to them, as in the web app. Without a call they stand alone.
        if calls.iter().any(|place| is_tool(&open.items[*place])) {
            let end = at + calls.len();
            at = end;
            // The last call of a running reply stands alone, so that it can be followed.
            let running = calls.iter().rposition(|place| open.items[*place].is_running());
            if calls.len() > 1 && running.is_none() {
                let key = format!("group:{}", item.id);
                let is_open = opened.contains(&key);
                rows.push(Row::Group { key, items: calls.to_vec(), open: is_open });
                if is_open {
                    for place in calls {
                        entry(open, *place, opened, true, rows);
                        strip(&[*place], true, rows);
                    }
                } else {
                    strip(calls, inset, rows);
                }
            } else {
                let shown = running.map_or(calls[0], |running| calls[running]);
                entry(open, shown, opened, inset, rows);
                strip(calls, inset, rows);
            }
            continue;
        }
        at += 1;
        match item.kind.as_str() {
            // The app saw the answer to `/usage` arrive by itself. The answer says enough.
            "notification" if entries.get(at).is_some_and(|next| is_report(&open.items[*next])) => {}
            "assistant_message" if !is_report(item) => rows.push(Row::Text(place)),
            "user_message" => rows.push(Row::Person(place)),
            "error" => rows.push(Row::Failure(place)),
            _ => entry(open, place, opened, inset, rows),
        }
    }
}

fn entry(open: &Conversation, item: usize, opened: &HashSet<String>, inset: bool, rows: &mut Vec<Row>) {
    rows.push(Row::Entry { item, inset });
    if opened.contains(&open.items[item].id) {
        rows.push(Row::Detail(item, inset));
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

fn last_line(text: &str) -> String {
    let line = text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    line.replace("**", "").trim_start_matches(['#', ' ']).to_owned()
}

/// The active phase shown in parentheses beside the live spinner, uniform across all providers.
fn live_phase(open: &Conversation, entries: &[usize]) -> &'static str {
    let active = entries.iter().rev().map(|place| &open.items[*place]).find(|item| {
        item.is_running() && !matches!(item.kind.as_str(), "user_message" | "todo_list" | "approval_request")
    });
    if let Some(item) = active {
        return match item.kind.as_str() {
            "command_execution" => "running command",
            "file_change" if item.field("operation") == "create" => "creating",
            "file_change" => "editing",
            "file_search" => "searching",
            "web_search" => "searching web",
            "dynamic_tool" => match item.field("toolName") {
                "Read" => "reading",
                "Grep" | "Glob" => "searching",
                "Edit" | "Write" | "NotebookEdit" => "editing",
                "WebFetch" | "WebSearch" => "searching web",
                _ => "using tool",
            },
            "subagent" => "subagent",
            "compaction" => "compacting",
            "reasoning" => "thinking",
            "assistant_message" => "writing",
            _ => "working",
        };
    }
    if entries.iter().any(|place| {
        let item = &open.items[*place];
        item.streaming && item.kind == "assistant_message"
    }) {
        return "writing";
    }
    "thinking"
}

/// One compact live sub-line under the spinner (`⎿ …`), without repeating the row directly above it.
fn live_detail(
    open: &Conversation,
    entries: &[usize],
    opened: &HashSet<String>,
    above: Option<&Row>,
) -> Option<String> {
    let above_item = match above {
        Some(Row::Entry { item, .. } | Row::Detail(item, _)) => Some(*item),
        _ => None,
    };
    // 1. Active or next step in the run's task list.
    if let Some(&place) = entries.iter().rev().find(|place| open.items[**place].kind == "todo_list")
        && above_item != Some(place)
    {
        let steps =
            open.items[place].more.get("steps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let total = steps.len();
        let done = steps.iter().filter(|step| step["status"] == "completed").count();
        if total > 0 && done < total {
            let active = steps.iter().find(|step| step["status"] == "in_progress");
            let next = active.or_else(|| steps.iter().find(|step| step["status"] != "completed"));
            if let Some(step) = next {
                let words = step["text"].as_str().or(step["step"].as_str()).unwrap_or_default().trim();
                if !words.is_empty() {
                    let prefix = if active.is_some() { "→" } else { "Next:" };
                    return Some(format!("{prefix} {words} ({done}/{total})"));
                }
            }
        }
    }
    // 2. Actual command when a running shell command shows only its description on the line above.
    if let Some(&place) = entries
        .iter()
        .rev()
        .find(|place| open.items[**place].kind == "command_execution" && open.items[**place].is_running())
    {
        let entry = &open.items[place];
        let desc = entry.field("description").trim();
        let cmd = first_line(entry.field("input"));
        if !desc.is_empty() && !cmd.is_empty() && cmd != desc {
            return Some(format!("$ {cmd}"));
        }
    }
    // 3. Running progress tally while earlier tool calls in a streak are hidden behind the active call.
    let tools: Vec<usize> = entries.iter().copied().filter(|place| is_tool(&open.items[*place])).collect();
    if tools.len() >= 2 && tools.iter().any(|place| open.items[*place].is_running()) {
        return Some(summary(open, &tools).1);
    }
    // 4. Latest thought line, if not already expanded or shown verbatim right above.
    if let Some(&place) = entries.iter().rev().find(|place| {
        let item = &open.items[**place];
        item.kind == "reasoning" && !item.text.trim().is_empty() && !opened.contains(&item.id)
    }) {
        let entry = &open.items[place];
        let excerpt = last_line(&entry.text);
        let repeated = above_item == Some(place) && excerpt == first_line(&entry.text);
        if !excerpt.is_empty() && !repeated {
            return Some(excerpt);
        }
    }
    None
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
        "reasoning" => (icons::CLOCK, item.text.replace("**", "").split_whitespace().collect::<Vec<_>>().join(" ")),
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
        "assistant_message" => (icons::GAUGE, crate::usage_report::summary(&item.text)),
        "notification" => (icons::FACTORY, item.field("summary").to_owned()),
        "proposed_plan" => (icons::CHECK, "Proposed plan".into()),
        "fork" => (icons::GIT_FORK, "Forked from conversation".into()),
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
            "approval_request" | "reasoning" => continue,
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

/// Stands among the opened parts for all folds.
const ALL_FOLDS: &str = "all folds";

/// The height of the label above a message that joined a running turn.
const DELIVERY: f32 = 16.0;

/// The space above a row, by what is before it.
fn space(before: Option<&Row>, row: &Row) -> f32 {
    let is_work = |row: &Row| matches!(row, Row::Group { .. } | Row::Entry { .. } | Row::Detail(..) | Row::Seen { .. });
    let Some(before) = before else { return 24.0 };
    match (before, row) {
        (Row::Person(_), Row::Fold { .. } | Row::Live { .. }) => 16.25,
        (Row::Person(_), row) if is_work(row) => 16.25,
        (Row::Person(_), _) | (_, Row::Person(_)) => 18.25,
        (Row::Fold { .. }, row) if is_work(row) => 6.72,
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

/// The conversation gets darker towards the heading, with the steps of `topbar-scroll-fade` in the web app.
fn fade_below_heading(painter: &egui::Painter, area: Rect, ground: Color32) {
    const HIGH: f32 = 24.0;
    let steps = [(0.0, 1.0), (0.1, 0.9), (0.24, 0.7), (0.42, 0.42), (0.62, 0.18), (0.82, 0.04), (1.0, 0.0)];
    // The scroll bar stays as it is.
    let strip = Rect::from_min_max(area.min, pos2(area.right() - 6.0, area.top() + HIGH));
    fade(painter, strip, ground, &steps);
}

/// The ground that comes in over the words, by steps of how far down and how much.
fn fade(painter: &egui::Painter, strip: Rect, ground: Color32, steps: &[(f32, f32)]) {
    if ground == theme::canvas() {
        return crate::scene::page_fade(painter, strip, steps);
    }
    let mut mesh = egui::Mesh::default();
    for (number, (down, dark)) in (0u32..).zip(steps) {
        let y = strip.top() + strip.height() * down;
        mesh.colored_vertex(pos2(strip.left(), y), tint(ground, *dark));
        mesh.colored_vertex(pos2(strip.right(), y), tint(ground, *dark));
        if number > 0 {
            let last = number * 2;
            mesh.add_triangle(last - 2, last - 1, last);
            mesh.add_triangle(last - 1, last, last + 1);
        }
    }
    painter.add(mesh);
}

/// Text fades out at the bottom while "Scroll to end" shows, so the button never lies over words that can be read.
fn fade_above_end(painter: &egui::Painter, area: Rect, ground: Color32) {
    // It goes on behind the round corners of the message box.
    const HIGH: f32 = 72.0;
    let bottom = area.bottom() + 20.0;
    let steps = [(0.0, 0.0), (0.24, 0.35), (0.43, 0.75), (0.58, 0.95), (0.78, 1.0), (1.0, 1.0)];
    // The scroll bar stays as it is.
    let strip = Rect::from_min_max(pos2(area.left(), bottom - HIGH), pos2(area.right() - 6.0, bottom));
    fade(painter, strip, ground, &steps);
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
    fn load_older(&mut self, scrolls_up: bool) -> bool {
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
        let asks = scrolls_up || self.timeline.goto.is_some();
        self.timeline.older_failed.take_if(|failed| asks && self.now - *failed > 1_000);
        // Before the first picture nobody knows yet how far it is to the top.
        let near = self.timeline.total > 0.0 && self.timeline.offset < 1500.0;
        let wanted = near || self.find.is_some() || self.timeline.goto.is_some();
        let waits = self.timeline.older.is_some() || self.timeline.older_failed.is_some() || !self.conversation.loaded;
        if let (Some(cursor), Some(thread), true) = (&self.conversation.history, &self.open, wanted && !waits) {
            let cookie = self.stored.sessions.get(&self.address).cloned().unwrap_or_default();
            let path = format!("/api/orchestration/threads/{thread}/history?cursor={cursor}");
            let (address, wake) = (self.address.clone(), crate::windows::waker(&self.ctx));
            let (send, answer) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = send.send(client::get(&address, &cookie, &path));
                wake();
            });
            self.timeline.older = Some(Older { cursor: cursor.clone(), answer });
        }
        false
    }

    /// `area` ends at the message box, and the conversation goes on `below` it, as in the web app.
    pub fn timeline(&mut self, ui: &mut Ui, area: Rect, below: f32) {
        let up = ui.rect_contains_pointer(area) && ui.input(|input| input.smooth_scroll_delta().y > 0.0);
        let grew = self.load_older(up);
        self.keep_writing(ui, area, up);
        // What is looked for can be in a part that is folded.
        match self.find.as_ref().is_some_and(crate::find::Find::finds) {
            true => self.timeline.opened.insert(ALL_FOLDS.into()),
            false => self.timeline.opened.remove(ALL_FOLDS),
        };
        self.stop_travel(ui, area);
        let dots = ui.pixels_per_point();
        let look = crate::look::changes();
        let worn = std::mem::replace(&mut self.timeline.look, look) != look;
        if std::mem::replace(&mut self.timeline.dots, dots) != dots || worn {
            // Texts are sharp only at the size for which they were laid out, and they keep their colors.
            self.timeline.documents.clear();
        }
        if let Some((_, below)) = self.timeline.place.as_mut().and_then(|place| place.at.as_mut()) {
            *below -= area.top();
        }
        let rows = rows(&self.conversation, &self.timeline.opened);
        self.timeline.end = if matches!(rows.last(), Some(Row::Text(_))) { LIVE_END } else { END };
        let (left, width) = column(area);
        let launching = self.composer.launching.as_ref().map(|it| it.thread.as_str());
        let id = self.open.as_deref().or(launching).unwrap_or_default().to_owned();
        let whole = area.with_max_y(area.bottom() + below);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(whole));
        // The wheel over the box moves the text in it.
        let boxed = Rect::from_min_max(pos2(left, area.bottom()), pos2(left + width, whole.bottom()));
        let mut goto = self.timeline.goto.take();
        let target = self.target(&rows, &mut goto, area.height());
        if std::mem::take(&mut self.timeline.to_end) {
            self.timeline.place = None;
        }
        let (sizes, offset) = self.measure(&mut inside, &rows, width, area.height(), target, grew);
        let (first, flow) = self.move_rows(ui, &rows, &sizes, (width, area.height(), offset), target.is_some());
        let (faint, lift) = match self.timeline.since {
            Some((since, _)) if self.timeline.launch_lift => {
                let progress = motion::since(ui.ctx(), since, motion::LAUNCH);
                if progress >= 1.0 {
                    self.timeline.launch_lift = false;
                }
                (motion::since(ui.ctx(), since, motion::COLORS), 16.0 * (1.0 - progress))
            }
            Some((since, least)) => (least + (1.0 - least) * motion::since(ui.ctx(), since, motion::PAGE), 0.0),
            None => (1.0, 0.0),
        };
        // The words go on behind the message box and end there, so that none come out below it.
        let ends = self.composer.place.map(|it| it.bottom() - 16.0);
        let ends = ends.filter(|ends| (area.bottom()..whole.bottom()).contains(ends)).unwrap_or(whole.bottom());
        let left_over = self.timeline.paint_old(&inside, whole.with_max_y(ends), self.conversation.loaded);
        self.timeline.old_area = Some(whole);
        let total: f32 = sizes.iter().map(|(gap, height)| gap + height).sum();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("conversation", &id))
            .auto_shrink(false)
            // A slow move would end in the wrong place when older messages arrive meanwhile.
            .animated(false);
        let covered = ui.rect_contains_pointer(boxed);
        if covered {
            scroll = scroll.scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR);
        }
        if !self.timeline.placed || (offset - self.timeline.offset).abs() > 0.01 {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        self.timeline.total = total;
        self.timeline.turns.clear();
        let shown = scroll.show_viewport(&mut inside, |ui, _| {
            ui.multiply_opacity(faint);
            ui.shrink_clip_rect(whole.with_max_y(ends));
            let top = ui.max_rect().top();
            self.timeline.flow.paint_leaving(ui, area.top(), motion::soon(ui.ctx()));
            let mut y = top;
            let mut near = None;
            let mut message = None;
            let mut written = Vec::new();
            for (place, row) in rows.iter().enumerate() {
                let (gap, height) = sizes[place];
                y += gap;
                // Rows far from the screen have no motion.
                let now = place.checked_sub(first).and_then(|place| flow.get(place));
                let now = now.copied().unwrap_or(Now { down: 0.0, shown: 1.0, until: f32::INFINITY });
                let rect = Rect::from_min_size(pos2(left, y + now.down + lift), vec2(width, height));
                match row {
                    Row::Person(item) => message = Some(*item),
                    Row::Text(item) => message = Some(*item),
                    _ => {}
                }
                if !covered && ui.rect_contains_pointer(rect.expand2(vec2(0.0, gap.max(0.0)))) {
                    near = match row {
                        Row::Foot { item, .. } | Row::Person(item) | Row::Text(item) => Some(*item),
                        _ => message,
                    };
                }
                if let Row::Person(item) = row {
                    self.timeline.turns.push(Turn { item: *item, top: y - top });
                }
                if let Row::Text(item) = row
                    && self.timeline.writing.contains_key(&self.conversation.items[*item].id)
                {
                    written.push((self.conversation.items[*item].id.clone(), rect));
                }
                if ui.is_rect_visible(rect) {
                    let said = match row {
                        Row::Person(item) | Row::Text(item) => Some(*item),
                        _ => None,
                    };
                    if let Some(item) = said {
                        self.begin_marks(ui, item);
                    }
                    self.status.drawn.messages |= matches!(row, Row::Person(_) | Row::Text(_));
                    let (since, clip, opacity) = (motion::mark(ui), ui.clip_rect(), ui.opacity());
                    ui.set_clip_rect(clip.with_max_y(clip.bottom().min(area.top() + now.until)));
                    ui.multiply_opacity(now.shown);
                    self.draw_safely(ui, row, rect);
                    ui.set_clip_rect(clip);
                    ui.set_opacity(opacity);
                    // The messages that wait go one by one, and by themselves.
                    if !matches!(row, Row::Queue) {
                        let key = key_of(row, &self.conversation.items);
                        self.timeline.flow.keep(key, motion::painted(ui, since));
                    }
                    if said.is_some() {
                        self.end_marks(ui, rect.top());
                    }
                }
                y += height;
            }
            self.timeline.near = near;
            self.timeline.written = written;
            self.end_writing(ui, whole.bottom() + 40.0);
            ui.allocate_rect(
                Rect::from_min_max(pos2(left, top), pos2(left + width, y + self.timeline.end + below)),
                Sense::hover(),
            );
        });
        self.timeline.offset = shown.state.clamped_offset().y;
        self.timeline.flow.scrolled(self.timeline.offset - offset);
        fade_below_heading(ui.painter(), area, (self.ground)());
        if self.conversation.loaded {
            self.timeline.placed = true;
            self.keep_place(&rows, &sizes, area);
        }
        self.timeline.seen = (self.timeline.offset, self.timeline.offset + area.height());
        let far = total + self.timeline.end - self.timeline.seen.1 > 40.0;
        let button = ui.scope_id().with(("to the end of", &id));
        // The message box of the last picture: the button rests just above it, on text that fades out.
        let rest = self.composer.place.filter(|it| it.top() > area.top() + 80.0 && it.top() <= whole.bottom());
        let end_area = rest.map_or(area, |it| area.with_max_y(it.top() - 4.0));
        motion::passing(&mut inside, button, (far, false), (motion::COLORS, 4.0), |ui, down| {
            fade_above_end(ui.painter(), end_area, (self.ground)());
            self.scroll_to_end(ui, end_area.translate(vec2(0.0, down)));
        });
        // It may be further up, in a part that is still to be loaded.
        let may_come =
            !self.conversation.loaded || (self.conversation.history.is_some() && self.timeline.older_failed.is_none());
        if may_come && self.timeline.goto.is_none() {
            self.timeline.goto = goto;
        }
        if self.timeline.older.is_some() && self.timeline.offset < 60.0 {
            let words = "Loading older messages…";
            let wide = xs(theme::muted()).lay(ui.painter(), words, 200.0).size().x;
            crate::light::loading_at(
                ui,
                pos2(area.center().x - wide / 2.0, area.top() + 4.0),
                xs(theme::muted()),
                words,
            );
        }
        let empty = !self.conversation.loaded && self.conversation.items.is_empty();
        let waits = empty && self.open.is_some() && !left_over;
        let shown = motion::shows(ui.ctx(), ui.scope_id().with(("loading", &id)), waits, motion::COLORS);
        if waits && shown > 0.0 {
            crate::light::loading(ui, area, "Loading…");
        }
    }

    /// Who turns the wheel while the page goes somewhere wants to stay where it is now.
    fn stop_travel(&mut self, ui: &Ui, area: Rect) {
        let now = motion::soon(ui.ctx());
        let turns = ui.input(|input| {
            let turned = |it: &egui::Event| matches!(it, egui::Event::MouseWheel { .. });
            input.smooth_scroll_delta() != egui::Vec2::ZERO || input.events.iter().any(turned)
        });
        if turns && self.timeline.travels > now && ui.rect_contains_pointer(area) {
            self.timeline.offset -= self.timeline.flow.stop(now);
            // No row has this name, so the offset counts.
            self.timeline.place = Some(Place { row: (u8::MAX, String::new()), down: 0.0, at: None });
            self.timeline.travels = 0.0;
        }
    }

    /// Tells the rows near the screen where they stand now. Gives the first of them, and how each is drawn.
    fn move_rows(
        &mut self,
        ui: &Ui,
        rows: &[Row],
        sizes: &[(f32, f32)],
        (width, high, offset): (f32, f32, f32),
        goes: bool,
    ) -> (usize, Vec<Now>) {
        let mut near = Vec::new();
        let (mut y, mut first) = (0.0, 0);
        for (place, (row, (gap, height))) in rows.iter().zip(sizes).enumerate() {
            y += gap;
            if y + height > offset - high && y < offset + high * 2.0 {
                if near.is_empty() {
                    first = place;
                }
                let key = key_of(row, &self.conversation.items);
                let grows = matches!(row, Row::Text(item) if self.timeline.writing.contains_key(&self.conversation.items[*item].id));
                near.push(Spot { key, top: y - offset, height: *height, grows });
            }
            y += height;
        }
        let to_last = first + near.len() == rows.len();
        let now = motion::soon(ui.ctx());
        let timeline = &mut self.timeline;
        let follows = timeline.place.is_none() && !timeline.holds;
        let travels = goes || (follows && !std::mem::replace(&mut timeline.followed, follows));
        timeline.followed = follows;
        let window = ui.ctx().content_rect().size();
        let was = std::mem::replace(&mut timeline.wide, (width, window));
        let ready = timeline.placed && self.conversation.loaded && !motion::still(ui.ctx());
        if !ready {
            timeline.flow.forget();
            if self.conversation.loaded && !timeline.placed {
                timeline.since = Some((ui.input(|input| input.time), 0.0));
            }
        } else if was.0 != width || was.1 != window {
            // Something opened beside it. While the edge of the window is dragged the text just follows.
            let opened = was.1 == window && !ui.input(|input| input.pointer.any_down());
            timeline.flow.forget();
            if opened {
                // The same words in shorter lines: they never go away.
                timeline.since = Some((ui.input(|input| input.time), 0.5));
            }
        } else if travels && (offset - timeline.offset).abs() > high {
            timeline.turn_over(ui.input(|input| input.time));
        } else if travels {
            timeline.travels = now + 0.18;
        }
        timeline.flow.update(near, to_last, high, travels, now);
        if timeline.flow.moving(now) {
            ui.ctx().request_repaint();
        }
        (first, timeline.flow.now(now))
    }

    /// The row that was asked for and where its top is to be: some way down, or in the middle.
    fn target(&mut self, rows: &[Row], goto: &mut Option<String>, high: f32) -> Option<(usize, Option<f32>)> {
        let items = &self.conversation.items;
        let find = |fits: &dyn Fn(&Item) -> bool| {
            rows.iter().position(|row| matches!(row, Row::Person(item) | Row::Text(item) if fits(&items[*item])))
        };
        if let Some(found) = self.find.as_mut()
            && let Some((id, _)) = &found.wanted
            && let Some(row) = find(&|item| item.id == *id)
        {
            found.wanted = None;
            return Some((row, found.within.map(|within| high / 2.0 - within)));
        }
        let id = goto.as_ref()?;
        let row = find(&|item| item.id == *id || item.message_id.as_ref() == Some(id))?;
        *goto = None;
        Some((row, Some(24.0)))
    }

    /// The space above each row and its height, and how far to scroll. Only rows near the screen are laid
    /// out. The others keep the height they had or get a guess, and when one of them turns out higher or
    /// lower, what the person reads stays where it is.
    fn measure(
        &mut self,
        ui: &mut Ui,
        rows: &[Row],
        width: f32,
        high: f32,
        target: Option<(usize, Option<f32>)>,
        grew: bool,
    ) -> (Vec<(f32, f32)>, f32) {
        let mut sizes = Vec::with_capacity(rows.len());
        let mut exact = Vec::with_capacity(rows.len());
        for (place, row) in rows.iter().enumerate() {
            let gap = space(place.checked_sub(1).map(|before| &rows[before]), row);
            let height = match row.varies() {
                Some(item) => self.about(row, item, width),
                None => self.height_of(ui, row, width),
            };
            sizes.push((gap, height));
            exact.push(row.varies().is_none());
        }
        let kept = self.timeline.place.as_ref().and_then(|kept| {
            let named = (kept.row.0, kept.row.1.as_str());
            let row = rows.iter().position(|row| row.name(&self.conversation.items) == named)?;
            Some((row, kept.down, kept.at))
        });
        let known = self.timeline.total;
        loop {
            let total: f32 = sizes.iter().map(|(gap, height)| gap + height).sum();
            let top = |row: usize| sizes[..row].iter().map(|(gap, height)| gap + height).sum::<f32>() + sizes[row].0;
            let offset = match (target, kept, &self.timeline.place) {
                (Some((row, Some(down))), ..) => top(row) - down,
                (Some((row, None)), ..) => top(row) + sizes[row].1 / 2.0 - high / 2.0,
                (None, Some((row, _, Some((part, below)))), _) => top(row) + sizes[row].1 * part - below,
                (None, Some((row, down, None)), _) => top(row) - down,
                (None, None, None) if !self.timeline.holds => f32::INFINITY,
                (None, None, None) => self.timeline.offset,
                (None, None, Some(_)) if grew => self.timeline.offset + total - known,
                (None, None, Some(_)) => self.timeline.offset,
            };
            let offset = offset.min(total + self.timeline.end - high).max(0.0);
            let mut changed = false;
            let mut y = 0.0;
            for (place, row) in rows.iter().enumerate() {
                let (gap, height) = sizes[place];
                y += gap;
                if !exact[place] && y + height > offset - high && y < offset + high * 2.0 {
                    exact[place] = true;
                    let now = self.height_of(ui, row, width);
                    changed |= (now - height).abs() > 0.01;
                    sizes[place].1 = now;
                    if let Some(item) = row.varies() {
                        self.timeline.heights.insert(self.conversation.items[item].id.clone(), now);
                    }
                }
                y += sizes[place].1;
            }
            if !changed {
                self.forget_far(rows, &exact);
                self.forget_far_pictures(rows, &exact);
                return (sizes, offset);
            }
        }
    }

    /// The height a row had, or a guess.
    fn about(&mut self, row: &Row, item: usize, width: f32) -> f32 {
        let entry = &self.conversation.items[item];
        if let Some(known) = self.timeline.heights.get(&entry.id) {
            return *known;
        }
        let height = match row {
            Row::Person(_) => {
                let text = guess(&entry.text, width * 0.8 - 24.0);
                (if text >= FOLDS { LONG } else { text }) + 52.0 + self.media(item, width).1
            }
            Row::Text(_) => guess(&entry.text, width - 8.0),
            _ => 100.0,
        };
        self.timeline.heights.insert(entry.id.clone(), height);
        height
    }

    /// Pictures that are far from the screen are loaded again when they come near.
    fn forget_far_pictures(&mut self, rows: &[Row], near: &[bool]) {
        let drawn = std::mem::take(&mut self.timeline.strip);
        if self.pictures.count() <= MOST_PICTURES {
            return;
        }
        let mut kept = drawn;
        for item in rows.iter().zip(near).filter(|(_, near)| **near).filter_map(|(row, _)| row.varies()) {
            kept.extend(self.files_of(item).iter().flatten().map(picture_key));
            let id = &self.conversation.items[item].id;
            if let Some((_, files)) = self.timeline.shown.get(id) {
                kept.extend(files.iter().map(|(_, path)| shown_key(id, path)));
            }
            if let Some((_, files)) = self.timeline.named.get(id) {
                kept.extend(files.iter().map(|path| crate::chat_files::poster_key(id, path)));
            }
        }
        kept.extend(self.enlarged.iter().map(|(key, _)| key.clone()));
        self.pictures.trim(MOST_PICTURES, |key| key.starts_with(ATTACHED), |key| kept.contains(key));
    }

    /// Texts that were laid out and are far from the screen now give their memory back.
    fn forget_far(&mut self, rows: &[Row], near: &[bool]) {
        if self.timeline.documents.len() < 64 {
            return;
        }
        let near = rows.iter().zip(near).filter(|(_, near)| **near).filter_map(|(row, _)| row.varies());
        let near: HashSet<&str> = near.map(|item| self.conversation.items[item].id.as_str()).collect();
        if self.timeline.documents.len() > near.len() * 2 {
            self.timeline.documents.retain(|id, _| near.contains(id.as_str()));
        }
    }

    /// Notes the first row on the screen, so that it stays there. At the end the end stays instead.
    fn keep_place(&mut self, rows: &[Row], sizes: &[(f32, f32)], area: Rect) {
        let (offset, high) = (self.timeline.offset, area.height());
        let pivot = self.timeline.pivot.take();
        let holds = std::mem::take(&mut self.timeline.holds);
        let at_end = !holds && offset >= self.timeline.total + self.timeline.end - high - 1.0;
        if at_end {
            self.timeline.place = None;
            return;
        }
        let mut y = 0.0;
        let pointer = pivot.map(|(pointer, growth)| {
            let pointer = pointer.filter(|y| (area.top()..area.bottom()).contains(y));
            (pointer.unwrap_or(area.center().y), growth)
        });
        // The row that stays where it is: the one at the pointer for a zoom, and else the first one that is seen.
        let line = offset + pointer.map_or(0.0, |(pointer, _)| pointer - area.top());
        for (row, (gap, height)) in rows.iter().zip(sizes) {
            y += gap;
            if y + height > line {
                let (kind, name) = row.name(&self.conversation.items);
                if let Some((pointer, growth)) = pointer {
                    let at = Some((((line - y) / height.max(1.0)).max(0.0), pointer * growth));
                    self.timeline.place = Some(Place { row: (kind, name.to_owned()), down: y - offset, at });
                    return;
                }
                self.timeline.place = Some(Place { row: (kind, name.to_owned()), down: y - offset, at: None });
                return;
            }
            y += height;
        }
    }

    fn scroll_to_end(&mut self, ui: &mut Ui, area: Rect) {
        let words = xs(theme::text()).weight(500.0).lay(ui.painter(), "Scroll to end", 120.0);
        let size = vec2(words.size().x + 32.0, 24.0);
        // The pet stands further to the left.
        let (left, width) = column(area);
        let place = Rect::from_min_size(pos2(left + width - size.x, area.bottom() - 34.0), size);
        let response = ui.interact(place, ui.scope_id().with("to the end"), Sense::click());
        let fill = motion::near(ui, &response, theme::popup(), theme::popup_control());
        theme::float_in(ui.painter(), place, 12.0, fill, theme::popup_line());
        icons::CHEVRON_DOWN.at(ui.painter(), place.min + vec2(6.0, 5.0), 14.0, theme::muted());
        ui.painter().galley(place.min + vec2(24.0, 4.0), words, theme::text());
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.timeline.to_end = true;
            ui.ctx().request_repaint();
        }
    }

    /// The open thread has just come to the screen, so what belongs to it is there at once.
    pub fn settles(&self) -> bool {
        self.open != self.composer.ready
    }

    fn open_chat_photo(&mut self, key: String) {
        let mut photos = Vec::new();
        let mut seen = HashSet::new();
        for entry in &self.conversation.items {
            if entry.kind == "user_message" {
                for file in entry.more.get("attachments").and_then(Value::as_array).into_iter().flatten() {
                    if file["type"] == "image" && file["id"].is_string() {
                        let id = picture_key(file);
                        if seen.insert(id.clone()) {
                            photos.push((id, json!({"_tag":"attachment","attachmentId":file["id"]})));
                        }
                    }
                }
            } else if entry.kind == "assistant_message" && entry.text.contains("![") {
                let text = if entry.streaming { settled(&entry.text) } else { entry.text.as_str() };
                for (_, path) in pictures_of(text, &self.config.home) {
                    let id = shown_key(&entry.id, &path);
                    if seen.insert(id.clone()) {
                        photos.push((id, json!({"_tag":"media-file","threadId":self.open,"path":path})));
                    }
                }
            }
        }
        self.timeline.gallery = photos;
        self.enlarged = Some((key, false));
    }

    /// Loads the pictures that a reply shows, and gives how large those are that were here once, by their address. The
    /// others are links.
    fn reply_pictures(&mut self, item: usize) -> markdown::Known {
        let entry = &self.conversation.items[item];
        if entry.kind != "assistant_message" || !entry.text.contains("![") {
            return markdown::Known::default();
        }
        let (id, version) = (entry.id.clone(), entry.version);
        let known = self.timeline.shown.get(&id).filter(|(known, _)| *known == version);
        let files = match known {
            Some((_, files)) => files.clone(),
            None => {
                let text = entry.text.as_str();
                let files = pictures_of(if entry.streaming { settled(text) } else { text }, &self.config.home);
                self.timeline.shown.insert(id.clone(), (version, files.clone()));
                files
            }
        };
        let mut known = markdown::Known::default();
        for (address, path) in files {
            let key = shown_key(&id, &path);
            let resource = json!({ "_tag": "media-file", "threadId": self.open, "path": path });
            self.load_picture(key.clone(), resource);
            if let Some(size) = self.pictures.size(&key) {
                known.sizes.insert(address, size);
            } else if let Some(Picture::Broken(_)) = self.pictures.get(&key) {
                known.gone.insert(address);
            } else {
                known.sizes.insert(address, vec2(256.0, 192.0));
            }
        }
        known
    }

    /// The pictures that these calls looked at, by their key, each with how to ask for it. What is gone is left out.
    fn pictures_seen(&self, items: &[usize]) -> Vec<(String, Value)> {
        let mut all = Vec::new();
        for item in items {
            let item = &self.conversation.items[*item];
            match seen(item) {
                Some(Seen::Kept(count)) => {
                    let name = read_path(item).and_then(|path| path.rsplit(['/', '\\']).next()).unwrap_or("Picture");
                    all.extend((0..count).map(|index| {
                        let resource = json!({
                            "_tag": "tool-output-image", "threadId": self.open, "itemId": item.id, "index": index
                        });
                        (format!("{}/{index}/{name}", item.id), resource)
                    }));
                }
                Some(Seen::File(path)) => {
                    let at_home = path.strip_prefix("~/").map(|rest| format!("{}/{rest}", self.config.home));
                    let path = at_home.unwrap_or(path);
                    let resource = json!({ "_tag": "media-file", "threadId": self.open, "path": path });
                    all.push((format!("{}/{path}", item.id), resource));
                }
                None => {}
            }
        }
        all.retain(|(key, _)| !matches!(self.pictures.get(&format!("{SMALL}{key}")), Some(Picture::Broken(_))));
        all
    }

    /// Draws small what an agent looked at, in one row. A click makes one large, and the arrows then go to the others.
    fn show_seen(&mut self, ui: &Ui, items: &[usize], rect: Rect) {
        let all = self.pictures_seen(items);
        let fit = (((rect.width() + SEEN_GAP) / (SEEN.x + SEEN_GAP)) as usize).max(1);
        for (number, (key, resource)) in all.iter().take(fit).enumerate() {
            let left = rect.left() + number as f32 * (SEEN.x + SEEN_GAP);
            let place = Rect::from_min_size(pos2(left, rect.top() + 4.0), SEEN);
            let small = format!("{SMALL}{key}");
            self.load_picture(small.clone(), resource.clone());
            crate::attach::thumbnail(ui, place, 8.0, self.pictures.get(&small));
            self.timeline.strip.insert(small);
            let more = all.len() - number - 1;
            if number + 1 == fit && more > 0 {
                theme::fill(ui.painter(), place, 8.0, Color32::from_black_alpha(150));
                let words = body(Color32::WHITE).weight(600.0).lay(ui.painter(), &format!("+{more}"), SEEN.x);
                ui.painter().galley(place.center() - words.size() / 2.0, words, Color32::WHITE);
            }
            theme::outline(ui.painter(), place, 8.0, tint(theme::text(), 0.12));
            let name = key.rsplit(['/', '\\']).next().unwrap_or_default();
            let response = ui
                .interact(place, ui.scope_id().with(("seen", key)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .hint(name);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if response.clicked() {
                let large = |key: &str| format!("{ATTACHED}{key}");
                self.load_picture(large(key), resource.clone());
                self.timeline.gallery = all.iter().map(|(key, how)| (large(key), how.clone())).collect();
                self.enlarged = Some((large(key), false));
            }
        }
    }

    /// Draws the pictures of a reply where its text left room for them. A click makes one large.
    fn show_reply_pictures(&mut self, ui: &Ui, id: &str, places: Vec<(Rect, String)>) {
        for (number, (place, address)) in places.into_iter().enumerate() {
            let files = self.timeline.shown.get(id).map(|(_, files)| files.as_slice()).unwrap_or_default();
            let Some((_, path)) = files.iter().find(|(known, _)| *known == address) else { continue };
            let key = shown_key(id, path);
            crate::attach::thumbnail(ui, place, 8.0, self.pictures.get(&key));
            theme::outline(ui.painter(), place, 8.0, tint(theme::text(), 0.08));
            let response = ui
                .interact(place, ui.scope_id().with(("picture", id, number)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            self.photo_menu(&response, &key, false);
            if response.clicked() {
                self.open_chat_photo(key);
            }
        }
    }

    /// Lays a text out if it changed since the last time, and gives its height.
    fn document(&mut self, ui: &Ui, item: usize, width: f32) -> f32 {
        let pictures = self.reply_pictures(item);
        let entry = &self.conversation.items[item];
        let now = ui.input(|input| input.time);
        let is_reply = entry.kind == "assistant_message";
        let (version, wide, document) = self.timeline.documents.entry(entry.id.clone()).or_default();
        let letters = document.letters();
        document.all_pictures = is_reply;
        let others = document.know_pictures(pictures);
        if others || *version != entry.version || *wide != width || document.wraps != markdown::wrap_changes(ui.ctx()) {
            #[cfg(test)]
            assert!(!entry.text.contains(tests::FAILS));
            let text = if entry.kind == "user_message" { split_reference(&entry.text).1 } else { &entry.text };
            let text = if entry.streaming { settled(text) } else { text };
            let known = *wide > 0.0;
            // Only what comes while it is seen is written out.
            let writes = is_reply && self.timeline.writes && *version != entry.version && (known || entry.is_new);
            let before = if writes && known { letters } else { 0 };
            document.keep_tags = entry.kind == "user_message";
            document.update(ui.painter(), text, width);
            if writes && document.letters() != before {
                let new = || Writing::new(before, now);
                let writing = self.timeline.writing.entry(entry.id.clone()).or_insert_with(new);
                writing.grow(document.letters(), now);
            }
            (*version, *wide) = (entry.version, width);
        }
        document.runs = is_reply && !entry.streaming && !self.is_side;
        document.cut = None;
        if is_reply && let Some(writing) = self.timeline.writing.get_mut(&entry.id) {
            document.cut = (!writing.is_done(now)).then(|| writing.cut(now));
            return writing.height(document.height_now(), now);
        }
        document.height
    }

    /// Shows the rest of what is being written at once. What comes later is written again.
    pub fn show_whole(&mut self) {
        self.timeline.writing.clear();
    }

    /// Whether a reply can be written out now, or the person does something that needs all of it.
    fn keep_writing(&mut self, ui: &Ui, area: Rect, scrolls_up: bool) {
        let looks_for = self.find.is_some() || self.timeline.goto.is_some();
        self.timeline.writes = self.timeline.placed && !looks_for && !motion::still(ui.ctx());
        let written = std::mem::take(&mut self.timeline.written);
        let selects = ui.input(|input| {
            let at = input.pointer.interact_pos().filter(|at| input.pointer.any_pressed() && area.contains(*at));
            at.is_some_and(|at| written.iter().any(|(_, rect)| rect.contains(at)))
                || input.events.iter().any(|event| matches!(event, egui::Event::Copy))
        });
        if !self.timeline.writes || scrolls_up || selects {
            self.show_whole();
        }
    }

    /// Asks for the next picture while something is written that is on the screen, and forgets what is done.
    fn end_writing(&mut self, ui: &Ui, bottom: f32) {
        // A picture showed them, or they are too far away for it.
        for item in self.conversation.items.iter_mut().rev().take(100).filter(|item| !item.text.is_empty()) {
            item.is_new = false;
        }
        let now = ui.input(|input| input.time);
        let seen = &self.timeline.written;
        self.timeline.writing.retain(|id, writing| {
            let place = seen.iter().find(|(known, _)| known == id);
            place.is_some_and(|(_, rect)| rect.bottom() < bottom) && !writing.is_over(now)
        });
        if !self.timeline.writing.is_empty() {
            ui.ctx().request_repaint();
        }
    }

    /// What tells this row apart, and the version of its text.
    fn version(&self, row: &Row) -> ((u8, String), u64) {
        let items = &self.conversation.items;
        let (kind, name) = row.name(items);
        ((kind, name.to_owned()), row.varies().map_or(0, |item| items[item].version))
    }

    fn is_broken(&self, row: &Row) -> bool {
        if self.timeline.broken.is_empty() {
            return false;
        }
        let (name, version) = self.version(row);
        self.timeline.broken.get(&name) == Some(&version)
    }

    fn note_broken(&mut self, ui: &Ui, row: &Row) {
        let (name, version) = self.version(row);
        self.timeline.broken.insert(name, version);
        ui.ctx().request_repaint();
    }

    /// The text of a row that could not be drawn, as it is.
    fn plain_text(&self, ui: &Ui, row: &Row, width: f32) -> std::sync::Arc<egui::Galley> {
        let text = row.varies().map_or("", |item| self.conversation.items[item].text.as_str());
        let text = if text.trim().is_empty() { "This part could not be shown." } else { text };
        body(theme::text()).wrap(ui.painter(), text, width - 8.0)
    }

    /// The height of a row. No text may end the program, so one that fails counts as plain text.
    fn height_of(&mut self, ui: &mut Ui, row: &Row, width: f32) -> f32 {
        if !self.is_broken(row) {
            if let Some(height) = safe::tried(|| self.height(ui, row, width)) {
                return height;
            }
            self.note_broken(ui, row);
        }
        safe::tried(|| self.plain_text(ui, row, width).size().y).unwrap_or(28.0)
    }

    fn draw_safely(&mut self, ui: &mut Ui, row: &Row, rect: Rect) {
        if !self.is_broken(row) {
            if safe::tried(|| self.draw(ui, row, rect)).is_none() {
                self.note_broken(ui, row);
            }
            return;
        }
        safe::tried(|| {
            let text = self.plain_text(ui, row, rect.width());
            let id = ui.scope_id().with(("plain", self.version(row).0));
            markdown::text(ui, rect.min + vec2(4.0, 0.0), &text, &[], id);
        });
    }

    fn height(&mut self, ui: &mut Ui, row: &Row, width: f32) -> f32 {
        let label = match row {
            Row::Person(item) if self.delivery(*item).is_some() => DELIVERY,
            _ => 0.0,
        };
        label + self.height_below_label(ui, row, width)
    }

    fn delivery(&self, item: usize) -> Option<(&'static str, Option<&'static str>)> {
        crate::folds::delivery(&self.conversation.items, item)
    }

    /// Above a message that joined a running turn stands that it did, and whether the agent has read it.
    fn delivery_label(&mut self, ui: &Ui, item: usize, rect: Rect) -> f32 {
        let Some((words, problem)) = self.delivery(item) else { return 0.0 };
        let painter = ui.painter();
        let mut right = rect.right() - 4.0;
        if crate::folds::is_unread(&self.conversation.items[item]) && self.can_read_now().is_some() {
            let name = "Send now";
            let text = xs(theme::text()).weight(600.0).lay(painter, name, 100.0);
            right -= text.size().x;
            let place = Rect::from_min_size(pos2(right, rect.top() - 2.5), text.size());
            let response = ui.interact(place.expand(4.0), ui.scope_id().with("read now"), Sense::click());
            let color = motion::near(ui, &response, theme::info_text(), theme::text());
            painter.galley_with_override_text_color(place.min, text, color);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let hint = "Claude reads it now. A running command goes on in the background.";
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .keys(self, hint, "thread.steerQueuedMessage")
                .clicked()
            {
                self.log_command("thread.steerQueuedMessage", None);
                self.read_now();
            }
            right -= 4.0 + xs(theme::muted()).lay(painter, "·", 20.0).size().x;
            xs(theme::muted()).at(painter, pos2(right, rect.top() - 2.5), "·");
            right -= 4.0;
        }
        let problem = problem.map(|problem| (problem, theme::error_text()));
        let dot = problem.filter(|_| !words.is_empty()).map(|_| ("·", theme::muted()));
        for (text, color) in [problem, dot, Some((words, theme::muted()))].into_iter().flatten() {
            let text = xs(color).lay(painter, text, 200.0);
            right -= text.size().x;
            painter.galley(pos2(right, rect.top() - 2.5), text, color);
            right -= 4.0;
        }
        if !words.is_empty() {
            icons::REDO_2.at(painter, pos2(right - 12.0, rect.top()), 12.0, theme::muted());
        }
        DELIVERY
    }

    fn height_below_label(&mut self, ui: &mut Ui, row: &Row, width: f32) -> f32 {
        match row {
            Row::Person(item) if self.shell_height(ui, *item, width).is_some() => {
                self.shell_height(ui, *item, width).unwrap_or_default() + 28.0
            }
            Row::Person(item) => {
                let text = self.document(ui, *item, (width * 0.8 - 24.0).floor());
                let quote = if split_reference(&self.conversation.items[*item].text).0.is_some() { QUOTE } else { 0.0 };
                let opened = self.timeline.opened.contains(&self.conversation.items[*item].id);
                let shown = if text >= FOLDS && !opened { LONG } else { text };
                self.ask_for_posters(*item);
                let media = self.media(*item, width).1;
                if media > 0.0 && self.conversation.items[*item].text.trim().is_empty() {
                    return media + 28.0;
                }
                shown + 24.0 + 28.0 + media + quote
            }
            Row::Fold { .. } => 35.75,
            Row::Live { detail: Some(_), .. } => 48.0,
            Row::Live { detail: None, .. } | Row::Group { .. } | Row::Entry { .. } => 28.0,
            Row::Seen { items, .. } if self.pictures_seen(items).is_empty() => 0.0,
            Row::Seen { .. } => SEEN.y + 10.0,
            Row::Detail(item, inset) if self.conversation.items[*item].kind == "reasoning" => {
                let done = if self.conversation.items[*item].is_running() { 0.0 } else { 24.0 };
                self.thought_text(ui, *item, *inset, width).size().y + 12.0 + done
            }
            Row::Detail(item, _) => self.detail_text(ui, *item, width).size().y + 24.0,
            Row::Text(item) => self.document(ui, *item, width - 8.0) + self.cards_height(*item, width - 8.0),
            Row::Foot { .. } => 24.0,
            Row::Approval => self.approval_card(ui, pos2(0.0, 0.0), width, false),
            Row::Queue => self.queue(ui, pos2(0.0, 0.0), width, false),
            Row::Failure(item) if crate::limited::is_limit(&self.conversation.items[*item]) => 28.0,
            Row::Failure(item) => 28.0 + self.failure_text(ui, *item, width).size().y,
        }
    }

    /// The pictures and the other files of a message.
    fn files_of(&self, item: usize) -> [Vec<Value>; 2] {
        let files = self.conversation.items[item].more.get("attachments").and_then(Value::as_array);
        let (pictures, others) = files.into_iter().flatten().cloned().partition(|file| file["type"] == "image");
        [pictures, others]
    }

    /// The files over the words of a message, once their videos are asked for.
    fn ask_for_posters(&mut self, item: usize) {
        let [_, others] = self.files_of(item);
        for file in &others {
            self.attached_poster(file);
        }
    }

    /// The size of a picture that a message has alone: its own shape, at most 192 high.
    fn lone_picture(&self, file: &Value, most: f32) -> Vec2 {
        let size = self.pictures.size(&picture_key(file)).unwrap_or(vec2(256.0, 192.0));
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
            let key = picture_key(&file);
            if matches!(self.pictures.get(&key), Some(Picture::Loading | Picture::Ready(_))) {
                let video = crate::chat_files::is_video(&file);
                let size = if video { self.lone_picture(&file, most) } else { App::card_size(most) };
                places.push((file, Rect::from_min_size(pos2(-size.x, y), size)));
                y += size.y + 4.0;
                continue;
            }
            places.push((file, Rect::from_min_size(pos2(-wide, y), vec2(wide, 40.0))));
            y += 44.0;
        }
        (places, y)
    }

    fn show_media(&mut self, ui: &mut Ui, corner: egui::Pos2, places: Vec<(Value, Rect)>) {
        for (file, place) in places {
            let place = place.translate(corner.to_vec2());
            let name = file["name"].as_str().unwrap_or("Attachment");
            if file["type"] != "image" && place.height() != 40.0 {
                let key = picture_key(&file);
                if crate::chat_files::is_video(&file) {
                    self.show_video(ui, place, &file, &key);
                } else {
                    self.show_attached(ui, place, &file, &key);
                }
                continue;
            }
            if file["type"] != "image" {
                let response = ui
                    .interact(place, ui.scope_id().with(("file", picture_key(&file))), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    self.open_attached(&file);
                }
                let painter = ui.painter();
                self.message_ground(painter, place, 12.0);
                self.message_line(painter, place, 12.0);
                crate::file_icons::draw(painter, place.min + vec2(12.0, 12.0), 16.0, name);
                let size = file["fullSizeBytes"].as_u64().or(file["sizeBytes"].as_u64()).unwrap_or(0);
                let size = xs(theme::muted()).lay(painter, &crate::attach::size_name(size), 90.0);
                let room = place.width() - 60.0 - size.size().x;
                painter.galley(pos2(place.right() - 12.0 - size.size().x, place.top() + 12.0), size, theme::text());
                sm(theme::text()).within(painter, place.min + vec2(36.0, 10.0), name, room);
                continue;
            }
            let key = picture_key(&file);
            if self.open.is_some() {
                let resource = json!({ "_tag": "attachment", "attachmentId": file["id"] });
                self.load_picture(key.clone(), resource);
            }
            crate::attach::thumbnail(ui, place, 16.0, self.pictures.get(&key));
            theme::outline(ui.painter(), place, 16.0, tint(theme::text(), 0.08));
            let response = ui
                .interact(place, ui.scope_id().with(&key), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .hint(name);
            self.photo_menu(&response, &key, false);
            if response.clicked() {
                self.open_chat_photo(key);
            }
        }
    }

    fn failure_text(&self, ui: &Ui, item: usize, width: f32) -> std::sync::Arc<egui::Galley> {
        let failure = self.conversation.items[item].more.get("failure");
        let text = failure.and_then(|failure| failure["message"].as_str()).unwrap_or("The agent gave no reason.");
        body(theme::text()).wrap(ui.painter(), text, width - 48.0)
    }

    /// A thought with its bold words, in the quiet color of the work around it.
    fn thought_text(&self, ui: &Ui, item: usize, inset: bool, width: f32) -> std::sync::Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width - if inset { 53.0 } else { 37.0 };
        let text = &self.conversation.items[item].text;
        let paragraphs = text.split("\n\n").map(str::trim).filter(|part| !part.is_empty());
        for (place, paragraph) in paragraphs.enumerate() {
            if place > 0 {
                job.append("\n", 0.0, sm(theme::muted()).format());
                job.append("\n", 0.0, sm(theme::muted()).size(8.0, 10.4).format());
            }
            let title = paragraph.starts_with('#');
            for (place, words) in paragraph.trim_start_matches(['#', ' ']).split("**").enumerate() {
                let weight = if title || place % 2 == 1 { 600.0 } else { 400.0 };
                job.append(words, 0.0, sm(theme::muted()).weight(weight).format());
            }
        }
        ui.painter().layout_job(job)
    }

    /// What is known about a tool call: its command or input, and what came out.
    fn detail_text(&mut self, ui: &Ui, item: usize, width: f32) -> std::sync::Arc<egui::Galley> {
        let entry = &self.conversation.items[item];
        let command = entry.kind == "command_execution";
        let mut text = match entry.kind.as_str() {
            "command_execution" => entry.field("input").to_owned(),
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
            "assistant_message" => entry.text.trim().to_owned(),
            _ => String::new(),
        };
        // The command has colors, what came out has not.
        let colored = if command { text.len() } else { 0 };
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
        let look = sm(theme::text()).size(12.0, 18.0).mono();
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width - 60.0;
        if command {
            job.append("$ ", 0.0, theme::Type { color: theme::muted(), ..look }.format());
            crate::highlight::command_into(&mut job, &text[..colored], look);
        }
        job.append(text[colored..].trim_end(), 0.0, look.format());
        ui.painter().layout_job(job)
    }

    /// The color of the agent of this conversation.
    fn accent(&self) -> Color32 {
        let driver = self.driver_of(&self.conversation.thread.model_selection.instance_id);
        crate::spark::accent(&driver.unwrap_or_default())
    }

    /// The star, a word for what the agent does, live tokens, phase, and an optional `⎿` detail line.
    fn live_line(&self, ui: &Ui, rect: Rect, run: &str, since: Option<i64>, phase: &str, detail: Option<&str>) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let (star, line) = (rect.min + vec2(14.0, 13.6), rect.min + vec2(32.0, 2.6));
        let seconds = since.map_or(0, |since| (self.now - since).max(0) / 1000);
        let took = if seconds == 0 { "0s".to_owned() } else { clock::took(seconds * 1000) };
        let look = |color| body(color).weight(600.0);
        let waiting = self.conversation.open_request().is_some();
        let (end, about) = if waiting {
            crate::spark::star(ui.painter(), star, theme::warning_text());
            let end = look(theme::warning_text()).label(ui, line, "Waiting for you").rect.width();
            (end, format!("({took})"))
        } else if run.is_empty() {
            let accent = self.accent();
            crate::spark::moving_star(ui, star, accent);
            let end = crate::spark::moving_word(ui, line, look(accent), "Starting…");
            (end, format!("({took})"))
        } else {
            let accent = self.accent();
            crate::spark::moving_star(ui, star, accent);
            let word = format!("{}…", crate::spark::word(run, seconds));
            let end = crate::spark::moving_word(ui, line, look(accent), &word);
            let mut parts = vec![took];
            if let Some(tokens) = crate::spark::tokens(self.conversation.live_output_tokens(run)) {
                parts.push(tokens);
            }
            if !phase.is_empty() {
                parts.push(phase.to_owned());
            }
            (end, format!("({})", parts.join(" · ")))
        };
        let room = (rect.width() - 32.0 - end - 8.0).max(20.0);
        body(theme::muted()).fit(ui, line + vec2(end + 8.0, 0.0), &about, room);
        if !waiting
            && !run.is_empty()
            && let Some(detail) = detail
        {
            let painter = ui.painter();
            let elbow = pos2(rect.left() + 14.0, rect.top() + 37.5);
            let stroke = egui::Stroke::new(1.2, tint(theme::muted(), 0.45));
            painter.line_segment([pos2(elbow.x, rect.top() + 24.0), elbow], stroke);
            painter.line_segment([elbow, pos2(rect.left() + 24.0, elbow.y)], stroke);
            let sub_room = (rect.width() - 38.0).max(20.0);
            sm(theme::muted()).fit(ui, pos2(rect.left() + 32.0, rect.top() + 28.0), detail, sub_room);
        }
    }

    fn draw(&mut self, ui: &mut Ui, row: &Row, rect: Rect) {
        let painter = ui.painter().clone();
        match row {
            Row::Person(item) => self.person(ui, *item, rect),
            Row::Fold { run, label, open, at } => {
                let response = ui.interact(rect, ui.scope_id().with(("fold", run)), Sense::click());
                let near = motion::lit(ui, &response, response.hovered());
                let color = motion::blend(theme::muted(), theme::text(), near);
                crate::spark::star(&painter, rect.min + vec2(14.0, 15.4), self.accent());
                let name = body(color).label(ui, rect.min + vec2(32.0, 4.0), label);
                let end = name.rect.width();
                let response = response | name;
                let turned = f32::from(u8::from(*open));
                let turned = motion::toward(ui.ctx(), response.id.with("arrow"), turned, motion::FOLD);
                motion::chevron(&painter, rect.min + vec2(43.0 + end, 15.4), 14.0, color, turned);
                self.time_at_end(&painter, rect, *at, 7.4, near);
                theme::rule(&painter, rect.left(), rect.right(), rect.bottom() - 1.0, theme::border());
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.toggle(run);
                }
            }
            Row::Live { run, since, phase, detail } => self.live_line(ui, rect, run, *since, phase, detail.as_deref()),
            Row::Group { key, items, .. } => {
                let (icon, text) = summary(&self.conversation, items);
                let at = self.conversation.items[items[0]].started_at;
                if self.work_line(ui, rect, key, icon, (&text, ""), None, at, false, false, Some(End::Done)) {
                    self.toggle(key);
                }
            }
            Row::Entry { item, inset } => {
                let entry = &self.conversation.items[*item];
                let (icon, mut text) = describe(entry, &self.root());
                if entry.kind == "reasoning" && self.timeline.opened.contains(&entry.id) {
                    text = if entry.is_running() { "Thinking" } else { "Thought" }.to_owned();
                }
                let answer = match entry.kind.as_str() {
                    "user_input_request" => answer_of(entry),
                    "run_interrupt_result" => Some(entry.field("message").to_owned()),
                    _ => None,
                };
                let (id, at, live) = (entry.id.clone(), entry.started_at, entry.is_running());
                // Without words about it the line shows the command itself.
                let bare = entry.kind == "command_execution" && entry.field("description").is_empty();
                let code = if bare { first_line(entry.field("input")) } else { String::new() };
                let is_call = is_tool(entry) || entry.kind == "subagent";
                let end = is_call.then(|| End::of(&entry.status, live));
                let rect = if *inset { rect.with_min_x(rect.left() + 16.0) } else { rect };
                if self.work_line(ui, rect, &id, icon, (&text, &code), answer.as_deref(), at, true, live, end) {
                    self.toggle(&id);
                }
            }
            Row::Seen { items, inset } => {
                let left = rect.left() + if *inset { 48.0 } else { 32.0 };
                self.show_seen(ui, items, rect.with_min_x(left));
            }
            Row::Detail(item, inset) if self.conversation.items[*item].kind == "reasoning" => {
                // It hangs from the icon of its line on a thin line.
                let left = rect.left() + if *inset { 30.0 } else { 14.0 };
                let galley = self.thought_text(ui, *item, *inset, rect.width());
                let bottom = rect.top() + 12.0 + galley.size().y;
                let line = Rect::from_min_max(pos2(left, rect.top() + 2.0), pos2(left + 1.0, bottom));
                theme::fill(&painter, line, 0.0, theme::active());
                let id = ui.scope_id().with(("detail", *item));
                markdown::text(ui, pos2(left + 17.0, rect.top() + 4.0), &galley, &[], id);
                if !self.conversation.items[*item].is_running() {
                    icons::CIRCLE_CHECK.at(&painter, pos2(left - 8.0, bottom + 2.0), 16.0, theme::muted());
                    sm(theme::muted()).label(ui, pos2(left + 18.0, bottom), "Done");
                }
            }
            Row::Detail(item, _) => {
                let galley = self.detail_text(ui, *item, rect.width());
                let place = Rect::from_min_max(rect.min + vec2(28.0, 0.0), rect.max - vec2(6.0, 6.0));
                theme::fill(&painter, place, 8.0, theme::code());
                let id = ui.scope_id().with(("detail", *item));
                markdown::text(ui, place.min + vec2(12.0, 9.0), &galley, &[], id);
            }
            Row::Text(item) => {
                let id = self.conversation.items[*item].id.clone();
                let Some((.., document)) = self.timeline.documents.get(&id) else { return };
                let at = rect.min + vec2(4.0, 0.0);
                let key = ui.scope_id().with(&id);
                document.show(ui, at, key);
                if let Some(mark) = crate::copied::passage(ui.ctx(), rect.intersect(ui.clip_rect()))
                    && let Some(words) = document.read_from(key, &mark)
                {
                    self.speech.selection = Some((mark.at, id.clone(), words));
                }
                // While a reply is written out, a picture comes when the words before it are there.
                let end = at.y + document.height_now() + 1.0;
                let places = document.pictures(at).into_iter().filter(|(place, _)| place.bottom() <= end);
                let places = places.map(|(place, address)| (place, address.to_owned())).collect();
                self.show_reply_pictures(ui, &id, places);
                self.show_cards(ui, *item, pos2(at.x, end - 1.0), rect.width() - 8.0);
            }
            Row::Approval => {
                self.approval_card(ui, rect.min, rect.width(), true);
            }
            Row::Queue => {
                self.queue(ui, rect.min, rect.width(), true);
            }
            Row::Foot { item, stopped } => self.foot(ui, *item, *stopped, rect),
            Row::Failure(item) => {
                let is_limit = crate::limited::is_limit(&self.conversation.items[*item]);
                let (color, name) = match is_limit {
                    true => (theme::warning_text(), "Usage limit reached."),
                    false => (theme::error_text(), "Provider error"),
                };
                icons::CIRCLE_ALERT.at(&painter, rect.min + vec2(6.0, 3.0), 16.0, color);
                body(color).weight(500.0).at(&painter, rect.min + vec2(32.0, 0.0), name);
                self.time_at_end(&painter, rect, self.conversation.items[*item].started_at, 0.0, 1.0);
                if is_limit {
                    return;
                }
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
        // What was clicked stays under the mouse, also at the end of the conversation.
        self.timeline.holds = true;
    }

    fn time_at_end(&self, painter: &egui::Painter, rect: Rect, at: Option<i64>, down: f32, shown: f32) {
        let Some(at) = at.filter(|_| shown > 0.0) else { return };
        let text = xs(tint(theme::muted(), shown)).lay(painter, &clock::stamp(at, self.now), 200.0);
        painter.galley(pos2(rect.right() - 6.0 - text.size().x, rect.top() + down), text, theme::muted());
    }

    /// One line of work. A call of a tool also says how it ended. Gives whether the person clicked it.
    #[allow(clippy::too_many_arguments)]
    fn work_line(
        &self,
        ui: &mut Ui,
        rect: Rect,
        key: &str,
        icon: Icon,
        // The words, and the command that they end with, if any.
        (text, code): (&str, &str),
        answer: Option<&str>,
        at: Option<i64>,
        arrow: bool,
        live: bool,
        end: Option<End>,
    ) -> bool {
        let response = ui.interact(rect, ui.scope_id().with(("work", key)), Sense::click());
        let painter = ui.painter();
        let near = motion::lit(ui, &response, response.hovered());
        let accent = crate::spark::color_of(icon);
        let color = match (end, icon) {
            // A call has one color from its sign to its last word, a little brighter under the mouse.
            (Some(end), _) => motion::blend(end.color(accent), theme::text(), 0.4 * near),
            (None, icons::CIRCLE_ALERT) => theme::warning_text(),
            (None, icons::FACTORY) => theme::text(),
            (None, _) => motion::blend(theme::muted(), theme::text(), near),
        };
        let open = arrow && self.timeline.opened.contains(key);
        let turned = f32::from(u8::from(open));
        let turned = motion::toward(ui.ctx(), response.id.with("arrow"), turned, motion::SLOWER);
        let sign = match end {
            Some(_) => color,
            None if live => accent,
            None if icon == icons::CIRCLE_ALERT => color,
            None => tint(color, 0.7),
        };
        icon.at(painter, rect.min + vec2(6.0, 5.6), 16.0, sign);
        let line = rect.min + vec2(32.0, 2.6);
        let weight = if icon == icons::CIRCLE_ALERT { 500.0 } else { 400.0 };
        let words = match end {
            Some(_) => {
                // A line for several calls has no arrow and tells how many there were.
                let text = text.lines().next().unwrap_or_default();
                let words = text.strip_suffix(code).unwrap_or(text);
                let pieces = crate::spark::pieces(words, !arrow);
                let mut job = egui::text::LayoutJob::default();
                for (piece, strong) in pieces {
                    let look = if strong { body(color).weight(600.0) } else { body(color) };
                    job.append(piece, 0.0, look.format());
                }
                if words.len() < text.len() {
                    crate::highlight::command_into(&mut job, code, body(color).size(13.0, 24.0).mono());
                }
                job.wrap = egui::text::TextWrapping {
                    max_width: rect.width() - 130.0,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                painter.layout_job(job)
            }
            None => body(color).weight(weight).lay(painter, text, rect.width() - 130.0),
        };
        let end = words.size().x;
        let mut response = response | theme::label(ui, line, words.clone(), color);
        // A thought can be opened, which its words alone do not tell.
        if arrow && icon == icons::CLOCK {
            motion::chevron(painter, line + vec2(end + 14.0, 12.0), 14.0, color, turned);
        }
        if live && ui.is_rect_visible(rect) {
            crate::light::over(ui, line, &words, theme::text());
        }
        if let Some(answer) = answer {
            let room = rect.width() - 140.0 - end;
            let color = if icon == icons::CIRCLE_STOP { tint(theme::muted(), 0.7) } else { theme::text() };
            response |= body(color).fit(ui, line + vec2(end + 6.0, 0.0), answer, room.max(20.0));
        }
        let end = if arrow { rect.with_max_x(rect.right() - 20.0) } else { rect };
        self.time_at_end(painter, end, at, 5.6, near);
        // The arrow of an open line stays, and points down.
        let shown = if open { 1.0 } else { near };
        if arrow && icon != icons::CLOCK && shown > 0.0 {
            let center = pos2(rect.right() - 10.0, rect.top() + 13.6);
            motion::chevron(painter, center, 12.0, tint(theme::muted(), 0.7 * shown), turned);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// A message of the person is blue in the main chat. In a side chat it is only a blue line, which tells the two apart.
    fn message_ground(&self, painter: &egui::Painter, place: Rect, radius: f32) {
        if !self.is_side {
            theme::fill(painter, place, radius, theme::message());
            crate::glass::edge(painter, place, radius);
        }
    }

    fn message_line(&self, painter: &egui::Painter, place: Rect, radius: f32) {
        if self.is_side {
            theme::outline_of(painter, place, radius, 1.5, tint(theme::primary(), 0.7));
        }
    }

    fn person(&mut self, ui: &mut Ui, item: usize, rect: Rect) {
        let rect = rect.with_min_y(rect.top() + self.delivery_label(ui, item, rect));
        if let Some((bottom, copied)) = self.shell_block(ui, item, rect) {
            self.person_foot(ui, item, rect, bottom, Some(copied));
            return;
        }
        let entry = &self.conversation.items[item];
        let id = entry.id.clone();
        let most = (rect.width() * 0.8 - 24.0).floor();
        let painter = ui.painter().clone();
        let Some((.., document)) = self.timeline.documents.get(&id) else { return };
        let opened = self.timeline.opened.contains(&id);
        let long = document.height >= FOLDS;
        let height = if long && !opened { LONG } else { document.height };
        let quote = split_reference(&entry.text).0.map(str::to_owned);
        let words =
            quote.as_ref().map(|label| (sm(theme::muted()).lay(&painter, label, most - 20.0).size().x + 20.0).ceil());
        let width = document.natural_width().max(words.unwrap_or(0.0)).min(most) + 24.0;
        let width = if long { most + 24.0 } else { width };
        let quoted = if quote.is_some() { QUOTE } else { 0.0 };
        let (places, media) = self.media(item, rect.width());
        let bubble =
            Rect::from_min_size(pos2(rect.right() - width, rect.top() + media), vec2(width, height + quoted + 24.0));
        let silent = media > 0.0 && entry.text.trim().is_empty();
        let bubble = if silent { bubble.with_max_y(bubble.top() - 4.0) } else { bubble };
        if !silent {
            self.message_ground(&painter, bubble, 16.0);
        }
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
            let ground = if self.is_side { (self.ground)() } else { theme::message() };
            let end = bubble.top() + text + quoted + 14.0;
            let fade = Rect::from_min_max(pos2(bubble.left(), end - 28.0), pos2(bubble.right(), end));
            let mut mesh = egui::Mesh::default();
            for (corner, share) in
                [(fade.left_top(), 0.0), (fade.right_top(), 0.0), (fade.left_bottom(), 1.0), (fade.right_bottom(), 1.0)]
            {
                mesh.colored_vertex(corner, tint(ground, share));
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            painter.add(mesh);
        }
        // Over the end that fades, or the line would have a gap there.
        if !silent {
            self.message_line(&painter, bubble, 16.0);
        }
        if long {
            let words = if opened { "Show less" } else { "Show full message" };
            let words = xs(theme::muted()).weight(500.0).lay(&painter, words, 200.0);
            let place = pos2(bubble.right() - 20.0 - words.size().x, bubble.top() + height + quoted - 2.0);
            let hit = Rect::from_min_size(place, words.size()).expand(4.0);
            painter.galley(place, words, theme::text());
            let response = ui.interact(hit, ui.scope_id().with(("long", &id)), Sense::click());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.toggle(&id);
            }
        }
        self.person_foot(ui, item, rect, bubble.bottom(), None);
    }

    /// The time and the buttons below a message of the person. Shows when the pointer is near.
    fn person_foot(&mut self, ui: &mut Ui, item: usize, rect: Rect, bottom: f32, copied: Option<String>) {
        let id = ui.scope_id().with(("foot of", &self.conversation.items[item].id));
        let shown = motion::shows(ui.ctx(), id, self.timeline.near == Some(item), motion::SLOWER);
        if shown == 0.0 {
            return;
        }
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("person foot", item)).max_rect(rect));
        ui.multiply_opacity(shown);
        let at = self.conversation.items[item].started_at;
        let top = bottom + 4.0;
        let copy = square(rect.right() - 28.0, top, 24.0);
        if icon_button(ui, copy, "Copy message", icons::COPY, 12.0, theme::muted()).clicked() {
            let whole = || split_reference(&self.conversation.items[item].text).1.to_owned();
            ui.copy_text(copied.unwrap_or_else(whole));
        }
        let mut end = rect.right() - 36.0;
        if self.can_rewind(item) {
            if small_button(ui, pos2(rect.right() - 54.0, top), "Edit from here", icons::PENCIL) {
                self.ask_rewind(item);
            }
            end -= 26.0;
        }
        let text =
            xs(theme::muted()).lay(ui.painter(), &at.map(|at| clock::stamp(at, self.now)).unwrap_or_default(), 200.0);
        theme::label(ui, pos2(end - text.size().x, top + 4.0), text, theme::muted());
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
        let stopped = stopped || self.conversation.items[item].status == "interrupted";
        // The last words are written where it stands.
        let written = self.timeline.writing.contains_key(&self.conversation.items[item].id);
        let id = ui.scope_id().with(("foot of", &self.conversation.items[item].id));
        // The owner wants the buttons of every reply there without the mouse over it.
        let shown = motion::shows(ui.ctx(), id, !written, motion::SLOWER);
        if shown == 0.0 {
            return;
        }
        // The buttons of a stopped reply and those under the mouse can be there together.
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("foot", item)).max_rect(rect));
        ui.multiply_opacity(shown);
        let painter = ui.painter().clone();
        let mut x = rect.left() + 4.0;
        if stopped {
            let text = sm(theme::muted()).size(10.0, 14.0).mono().lay(&painter, "interrupted", 100.0);
            let pill = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(text.size().x + 14.0, 20.0));
            theme::fill(&painter, pill, 10.0, theme::panel());
            theme::label(ui, pill.center() - text.mesh_bounds.center().to_vec2(), text, theme::muted());
            x += pill.width() + 8.0;
        }
        if icon_button(ui, square(x, rect.top(), 24.0), "Copy reply", icons::COPY, 12.0, theme::muted()).clicked() {
            ui.copy_text(self.conversation.items[item].text.clone());
        }
        x += 32.0;
        let reply = &self.conversation.items[item];
        let button = square(x, rect.top(), 24.0);
        let read = if self.speech.playing(&reply.id) {
            crate::speech::stop_button(ui, button)
        } else {
            icon_button(ui, button, "Read aloud", icons::VOLUME_2, 14.0, theme::muted())
        };
        if read.clicked() && self.speech.toggle(&reply.id, &reply.text).is_err() {
            self.say("Could not read this aloud.");
        }
        x += 32.0;
        let run = self.conversation.items[item].run_id.clone();
        let ended = |run: &String| self.conversation.runs.get(run).is_none_or(|run| run.completed_at.is_some());
        if let Some(run) = run.filter(|run| !stopped && ended(run) && !self.is_outside_open()) {
            let fork = icon_control(ui, square(x, rect.top(), 24.0), "Fork", icons::GIT_FORK, 12.0, theme::muted());
            if fork.hint("Fork from this response").clicked() {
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
        xs(theme::muted()).label(
            ui,
            pos2(x, rect.top() + 4.0),
            &at.map(|at| clock::stamp(at, self.now)).unwrap_or_default(),
        );
    }
}

fn entry_input(full: &Value) -> &str {
    full["input"].as_str().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A message that cannot be laid out at all.
    pub const FAILS: &str = "this message fails";

    #[test]
    fn a_message_that_cannot_be_drawn_is_shown_as_plain_text() {
        let (mut app, _wire) = crate::app::fake::window();
        app.conversation = conversation(
            "completed",
            &[
                ("user_message", json!({ "text": "hello" })),
                ("assistant_message", json!({ "text": FAILS, "streaming": false })),
            ],
        );
        app.conversation.loaded = true;
        let ctx = app.ctx.clone();
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                theme::install(ui.ctx());
                let area = ui.max_rect();
                app.timeline(ui, area, 0.0);
            });
            out.textures_delta.clear();
        }
        assert_eq!(app.timeline.broken.len(), 1);
        assert!(app.timeline.turns.len() == 1 && app.timeline.total > 40.0);
        // The next piece of the text is tried again.
        app.conversation.items[1].text = "fine".into();
        app.conversation.items[1].version += 1;
        assert!(!app.is_broken(&Row::Text(1)));
    }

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
    fn the_answer_to_usage_is_one_line_until_it_is_opened() {
        let text = "You are currently using your subscription\n\nCurrent session: 100% used · resets 2am";
        for status in ["running", "completed"] {
            let open = conversation(
                status,
                &[("notification", json!({ "summary": "Updated" })), ("assistant_message", json!({ "text": text }))],
            );
            let mut opened = HashSet::new();
            let line = Row::Entry { item: 1, inset: false };
            let closed = rows(&open, &opened);
            let drawn = |row: &&Row| !matches!(row, Row::Live { .. });
            assert_eq!(closed.iter().filter(drawn).collect::<Vec<_>>(), [&line]);
            opened.insert(open.items[1].id.clone());
            assert!(rows(&open, &opened).contains(&Row::Detail(1, false)));
        }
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
        // The thought before the calls is a part of them, and shows with them.
        assert!(matches!(&all[2], Row::Group { items, open: false, .. } if items == &[2, 3, 4]));
        assert_eq!(all[3], Row::Text(5));
        opened.insert("group:i2".into());
        let all = rows(&open, &opened);
        assert_eq!(all[3..6], [2, 3, 4].map(|item| Row::Entry { item, inset: true }));
    }

    #[test]
    fn messages_that_joined_a_turn_stay_with_the_answers_before_them() {
        let long = "The first answer has everything that was asked for. ".repeat(4);
        let steer = json!({ "text": "and also this", "inputIntent": "steer", "startedAt": "2026-01-01T00:00:01.000Z" });
        let reply = json!({ "text": "Also done", "completedAt": "2026-01-01T00:00:01.500Z" });
        let kinds = [
            ("user_message", json!({ "text": "go" })),
            ("command_execution", json!({ "input": "ls" })),
            ("assistant_message", json!({ "text": long })),
            ("user_message", steer.clone()),
            ("reasoning", json!({ "text": "Hm" })),
            ("assistant_message", reply),
        ];
        let open = conversation("completed", &kinds);
        let mut opened = HashSet::new();
        let all = rows(&open, &opened);
        assert!(matches!(&all[1], Row::Fold { label, open: false, .. } if label == "Worked for 1.5s"), "{all:?}");
        assert_eq!(all[2..4], [Row::Text(2), Row::Person(3)]);
        assert!(matches!(&all[4], Row::Fold { label, open: false, .. } if label == "Continued for 500ms"), "{all:?}");
        assert_eq!(all[5..], [Row::Text(5), Row::Foot { item: 5, stopped: false }]);
        assert_eq!(crate::folds::delivery(&open.items, 3), Some(("Steer", None)));
        // Each part opens by itself.
        opened.insert("r:steer:i3".into());
        assert_eq!(rows(&open, &opened)[5], Row::Entry { item: 4, inset: false });
        // A short note before it is work.
        let mut open = open;
        open.items[2].text = "Let me check that first.".into();
        assert_eq!(rows(&open, &HashSet::new())[2], Row::Person(3));
        // While the agent has not read it, it stands at the end.
        let mut unread = steer;
        unread["status"] = "pending".into();
        let kinds = [
            ("user_message", json!({ "text": "go" })),
            ("user_message", unread),
            ("command_execution", json!({ "input": "ls", "status": "running" })),
        ];
        let open = conversation("running", &kinds);
        assert_eq!(rows(&open, &HashSet::new()).last(), Some(&Row::Person(1)));
        assert_eq!(crate::folds::delivery(&open.items, 1), Some(("Read at the next step", None)));
        let taken = conversation(
            "running",
            &[
                ("user_message", json!({ "text": "go" })),
                ("user_message", json!({ "text": "stop", "status": "withdrawn", "inputIntent": "steer" })),
            ],
        );
        assert!(rows(&taken, &HashSet::new()).iter().all(|row| !matches!(row, Row::Person(1))));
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
        // What it does now stands below all that it did.
        assert_eq!(all.len(), 4);
        assert!(matches!(all[3], Row::Live { phase: "thinking", .. }), "{all:?}");
        let kinds = [
            ("user_message", json!({ "text": "go" })),
            ("command_execution", json!({ "status": "running", "description": "Run tests", "input": "cargo test" })),
        ];
        let all = rows(&conversation("running", &kinds), &HashSet::new());
        assert!(
            matches!(all.last(), Some(Row::Live { phase: "running command", detail: Some(detail), .. }) if detail == "$ cargo test"),
            "{all:?}"
        );
        // Active todo step shows in the sub-line when another step stands above the spinner.
        let todo_kinds = [
            ("user_message", json!({ "text": "go" })),
            (
                "todo_list",
                json!({ "status": "completed", "steps": [
                    { "status": "completed", "text": "Inspect code" },
                    { "status": "in_progress", "text": "Add live spinner" },
                    { "status": "pending", "text": "Run tests" }
                ]}),
            ),
            ("dynamic_tool", json!({ "status": "running", "toolName": "Read", "title": "Read spark.rs" })),
        ];
        let all = rows(&conversation("running", &todo_kinds), &HashSet::new());
        assert!(
            matches!(all.last(), Some(Row::Live { phase: "reading", detail: Some(detail), .. }) if detail == "→ Add live spinner (1/3)"),
            "{all:?}"
        );
        // Multi-tool streak shows the progress tally under the spinner while earlier calls are hidden.
        let streak = [
            ("user_message", json!({ "text": "go" })),
            ("dynamic_tool", json!({ "status": "completed", "toolName": "Read", "title": "Read a.rs" })),
            ("file_change", json!({ "status": "running", "fileName": "/w/a.rs", "operation": "edit" })),
        ];
        let all = rows(&conversation("running", &streak), &HashSet::new());
        assert!(
            matches!(all.last(), Some(Row::Live { phase: "editing", detail: Some(detail), .. }) if detail == "Read 1 file and changed 1 file"),
            "{all:?}"
        );
    }

    #[test]
    fn work_is_told_in_the_words_of_the_web_app() {
        let open = tools("completed");
        assert_eq!(summary(&open, &[2, 3, 4]).1, "Ran 1 command and changed 1 file");
        assert_eq!(describe(&open.items[4], "/w/app").1, "Created app/a.txt");
        assert_eq!(describe(&open.items[3], "").1, "Run a command");
        assert_eq!(short_path("C:\\w\\app\\src\\x.rs", "C:\\w\\app\\"), "app/src/x.rs");
    }

    /// A window with a thread of this many turns, and what draws its conversation once.
    fn window(turns: usize) -> (App, impl FnMut(&mut App, f32)) {
        let (mut app, _) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let mut items = Vec::new();
        for turn in 0..turns {
            let text = format!("**{turn}** some words `and` code. ").repeat(1 + turn % 40);
            for (kind, text) in [("user_message", format!("Question {turn}")), ("assistant_message", text)] {
                let (id, ordinal) = (format!("{kind}-{turn}"), items.len());
                items.push(json!({ "id": id, "ordinal": ordinal, "type": kind, "status": "completed", "text": text }));
            }
        }
        let thread = json!({ "id": "a", "projectId": "p", "lineage": {} });
        let projection = json!({ "thread": thread, "turnItems": items });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        let frame = |app: &mut App, wheel: f32| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
            let mut input = egui::RawInput { screen_rect: Some(area), ..Default::default() };
            input.events.push(egui::Event::PointerMoved(area.center()));
            if wheel != 0.0 {
                let (unit, phase) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move);
                let (delta, modifiers, source) =
                    (vec2(0.0, wheel), egui::Modifiers::NONE, egui::MouseWheelSource::Unknown);
                input.events.push(egui::Event::MouseWheel { unit, delta, phase, modifiers, source });
            }
            let ctx = app.ctx.clone();
            ctx.run_ui(input, |ui| app.timeline(ui, area, 0.0)).textures_delta.clear();
        };
        (app, frame)
    }

    /// Draws the conversation at this time, and gives whether another picture is wanted at once.
    fn draw_at(app: &mut App, time: f64, events: Vec<egui::Event>) -> bool {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let input = egui::RawInput { screen_rect: Some(area), time: Some(time), events, ..Default::default() };
        let mut output = app.ctx.clone().run_ui(input, |ui| app.timeline(ui, area.with_max_y(700.0), 100.0));
        output.textures_delta.clear();
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay < std::time::Duration::from_millis(20)
    }

    #[test]
    fn a_zoom_keeps_what_is_at_the_pointer_or_at_the_end() {
        let (mut app, _) = window(60);
        crate::zoom::begin(&app.ctx, 1.0, 1.0);
        let draw = |app: &mut App, time: f64| {
            let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 900.0) / app.ctx.zoom_factor());
            let input = egui::RawInput { screen_rect: Some(area), time: Some(time), ..Default::default() };
            let list = Rect::from_min_max(pos2(250.0, 80.0), area.max - vec2(0.0, 40.0));
            app.ctx.clone().run_ui(input, |ui| app.timeline(ui, list, 0.0)).textures_delta.clear();
        };
        (0..4).for_each(|step| draw(&mut app, 1.0 + f64::from(step)));
        let at_end = |app: &App| app.timeline.place.is_none();
        assert!(at_end(&app));
        app.zoom_by(&app.ctx.clone(), 1, Some(pos2(700.0, 400.0)));
        (0..4).for_each(|step| draw(&mut app, 6.0 + f64::from(step)));
        assert!(at_end(&app), "the end is still on the screen");
        app.timeline.goto = Some("assistant_message-38".into());
        (0..4).for_each(|step| draw(&mut app, 11.0 + f64::from(step)));
        let shows = |app: &App| {
            let id = "assistant_message-38";
            (seen(app, (0, id)).unwrap().0 + 80.0, app.timeline.heights[id])
        };
        for (step, part) in [(1, 0.6), (1, 0.7), (-1, 0.5), (0, 0.6)] {
            let before = app.ctx.zoom_factor();
            let (top, height) = shows(&app);
            let y = top + part * height;
            app.zoom_by(&app.ctx.clone(), step, Some(pos2(700.0, y)));
            let time = app.ctx.input(|input| input.time) + 1.0;
            (0..3).for_each(|step| draw(&mut app, time + f64::from(step)));
            let (top, height) = shows(&app);
            // The same words are at the same pixel.
            let (is, was) = ((top + part * height) * app.ctx.zoom_factor(), y * before);
            assert!((is - was).abs() < 3.0, "{is} {was}");
            let sharp =
                app.timeline.documents.values().all(|(.., document)| document.is_for(app.ctx.pixels_per_point()));
            assert!(sharp);
        }
    }

    /// A new reply, or the whole text of one, as the server sends it.
    fn say(app: &mut App, sequence: u64, text: &str, streaming: bool) {
        let item = json!({ "id": "new", "ordinal": 9_999, "type": "assistant_message", "text": text, "streaming": streaming,
            "status": if streaming { "running" } else { "completed" } });
        let event = json!({ "type": "turn-item.updated", "payload": item });
        assert!(app.conversation.apply(json!({ "kind": "event", "sequence": sequence, "event": event })).is_ok());
    }

    #[test]
    fn a_reply_that_comes_as_a_whole_is_written_out() {
        let (mut app, _) = window(30);
        // What was there when the thread opened just stands there.
        assert!(!(1..6).map(|step| draw_at(&mut app, f64::from(step) * 0.1, vec![])).last().unwrap());
        let before = app.timeline.total;
        let text = "Some **bold** words and [a link](https://example.com) in a reply.\n\n".repeat(25)
            + "| a | b |\n| - | - |\n| 1 | 2 |\n\n```rust\nlet a = 1;\nlet b = 2;\n```\n\n- one\n- two\n\n---\n\nEnd.";
        say(&mut app, 2, &text, false);
        let end = |app: &App| app.timeline.total + app.timeline.end - 700.0 - app.timeline.offset;
        let mut last = before;
        for step in 0..6 {
            let again = draw_at(&mut app, 1.0 + f64::from(step) * 0.016, vec![]);
            let grown = app.timeline.total - last;
            assert!(again && grown >= 0.0, "{step}: {grown}");
            assert!(end(&app).abs() < 1.0, "the page follows the end");
            last = app.timeline.total;
        }
        let whole = |app: &App| app.timeline.documents["new"].2.height;
        assert!(last - before < whole(&app) * 0.9);
        draw_at(&mut app, 1.3, vec![]);
        draw_at(&mut app, 1.5, vec![]);
        assert!(app.timeline.writing.is_empty());
        // Once written, the buttons under the reply fade in, which is the last motion.
        for step in [1.6, 1.8, 2.0] {
            draw_at(&mut app, step, vec![]);
        }
        assert!(!draw_at(&mut app, 2.1, vec![]));
        assert!(app.timeline.total - before > whole(&app));
    }

    /// Where the shapes of the last picture stand that have these words, and how much of them shows.
    fn seen(app: &App, name: (u8, &str)) -> Option<(f32, f32)> {
        let row = app.timeline.flow.place_of(egui::Id::unique(name).value(), motion::soon(&app.ctx))?;
        Some((row.0, row.1))
    }

    #[test]
    fn a_fold_opens_and_closes_in_one_motion_and_the_clicked_line_stays() {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        app.conversation = tools("completed");
        for step in 0..5 {
            draw_at(&mut app, f64::from(step) * 0.2, vec![]);
        }
        let at = |app: &App| (seen(app, (4, "r")).unwrap().0, seen(app, (0, "i5")).unwrap().0);
        let (fold, answer) = at(&app);
        app.toggle("r");
        assert!(draw_at(&mut app, 1.0, vec![]));
        assert_eq!(at(&app), (fold, answer), "the first picture is like the last one");
        let group = |app: &App| seen(app, (5, "group:i2")).unwrap();
        draw_at(&mut app, 1.05, vec![]);
        let half = at(&app).1;
        assert!(at(&app).0 == fold && half > answer + 4.0 && half < answer + 28.0, "{half}");
        assert!(group(&app).1 > 0.1 && group(&app).1 < 0.95);
        // Closed on its way: back from where it is.
        app.toggle("r");
        draw_at(&mut app, 1.051, vec![]);
        assert!((at(&app).1 - half).abs() < 2.0);
        for step in 0..5 {
            draw_at(&mut app, 1.3 + f64::from(step) * 0.1, vec![]);
        }
        assert_eq!(at(&app), (fold, answer));
        assert!(!draw_at(&mut app, 1.9, vec![]), "at rest nothing is drawn");
    }

    #[test]
    fn a_near_place_glides_and_a_far_one_is_there_at_once() {
        let (mut app, _) = window(60);
        for step in 0..5 {
            draw_at(&mut app, f64::from(step) * 0.2, vec![]);
        }
        let end = app.timeline.offset;
        let down = |app: &App| seen(app, (0, "user_message-56")).map(|it| it.0);
        let before = down(&app).unwrap();
        app.timeline.goto = Some("user_message-56".into());
        draw_at(&mut app, 1.0, vec![]);
        draw_at(&mut app, 1.06, vec![]);
        let half = down(&app).unwrap();
        assert!((half - 24.0).abs() > 2.0 && (half - before).abs() > 2.0, "{before} {half}");
        // Older messages that come meanwhile change nothing about the way.
        let older = json!([{ "item": { "id": "old", "type": "user_message", "text": "Long ago" } }]);
        app.conversation.add_older(json!({ "items": older }));
        draw_at(&mut app, 1.3, vec![]);
        draw_at(&mut app, 1.4, vec![]);
        assert!((down(&app).unwrap() - 24.0).abs() < 1.0);
        // At rest older messages change nothing on the screen.
        assert!(!draw_at(&mut app, 1.8, vec![]));
        app.conversation.add_older(
            json!({ "items": [{ "item": { "id": "older", "type": "user_message", "text": "Longer ago" } }] }),
        );
        draw_at(&mut app, 1.9, vec![]);
        assert!(
            !app.timeline.flow.moving(1.9) && app.timeline.old.is_empty() && (down(&app).unwrap() - 24.0).abs() < 1.0
        );
        app.timeline.goto = Some("user_message-3".into());
        draw_at(&mut app, 2.0, vec![]);
        assert!(app.timeline.offset < end / 2.0 && !app.timeline.old.is_empty());
        assert!((seen(&app, (0, "user_message-3")).unwrap().0 - 24.0).abs() < 1.0);
        draw_at(&mut app, 2.3, vec![]);
        draw_at(&mut app, 2.4, vec![]);
        assert!(!draw_at(&mut app, 2.5, vec![]) && app.timeline.old.is_empty());
    }

    #[test]
    fn who_does_something_with_a_reply_gets_all_of_it() {
        let press = |at| {
            let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
            let press = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers };
            vec![egui::Event::PointerMoved(at), press(true), press(false)]
        };
        let text = "Some words in a reply. ".repeat(80);
        let started = || {
            let (mut app, _) = window(30);
            draw_at(&mut app, 0.1, vec![]);
            draw_at(&mut app, 0.2, vec![]);
            say(&mut app, 2, &text, true);
            assert!(draw_at(&mut app, 1.0, vec![]) && draw_at(&mut app, 1.08, vec![]));
            assert!(app.timeline.documents["new"].2.cut.is_some());
            app
        };
        let mut app = started();
        let place = app.timeline.written[0].1.center();
        draw_at(&mut app, 1.081, press(pos2(place.x, 10.0)));
        assert!(app.timeline.documents["new"].2.cut.is_some(), "a click elsewhere changes nothing");
        draw_at(&mut app, 1.082, press(place));
        assert!(app.timeline.documents["new"].2.cut.is_none());
        // What comes after that is written again, and nothing before it.
        say(&mut app, 3, &text.repeat(2), true);
        draw_at(&mut app, 1.5, vec![]);
        let cut = app.timeline.documents["new"].2.cut.unwrap();
        assert!(cut.solid > 1_700.0 && cut.at < 2_000.0, "{cut:?}");
        let mut app = started();
        draw_at(&mut app, 1.081, vec![egui::Event::Copy]);
        assert!(app.timeline.documents["new"].2.cut.is_none());
        let mut app = started();
        app.stored.set_draft("a", "go on".into());
        app.send(false);
        draw_at(&mut app, 1.081, vec![]);
        assert!(app.timeline.writing.is_empty());
    }

    #[test]
    fn no_words_come_out_below_the_message_box() {
        let (mut app, _) = window(200);
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let mut below = 0;
        for step in 0..12u8 {
            app.timeline.goto = None;
            let time = Some(1.0 + f64::from(step));
            let events = vec![
                egui::Event::PointerMoved(pos2(500.0, 200.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, 37.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Unknown,
                },
            ];
            let input = egui::RawInput { screen_rect: Some(area), time, events, ..Default::default() };
            let mut output = app.ctx.clone().run_ui(input, |ui| {
                app.timeline(ui, area.with_max_y(800.0 - app.room), app.room);
                app.room = app.composer(ui, area);
            });
            output.textures_delta.clear();
            let ends = app.composer.place.unwrap().bottom();
            if step > 2 {
                let words = output.shapes.iter().filter(|it| matches!(it.shape, egui::Shape::Text(_)));
                below +=
                    words.filter(|it| it.shape.visual_bounding_rect().intersect(it.clip_rect).bottom() > ends).count();
            }
        }
        assert_eq!(below, 0);
    }

    /// Not a test: says how long pictures take. `cargo test --release -- --ignored --nocapture pictures_take`
    #[test]
    #[ignore = "only measures"]
    fn pictures_take() {
        let (mut app, _) = window(1_000);
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let mut time = 0.0;
        // Pictures until nothing moves, at most this many: how many, how long all took and the slowest one, in ms.
        let mut run = |app: &mut App, name: &str, most: usize| {
            let (mut all, mut worst, mut count) = (0.0f64, 0.0f64, 0);
            for _ in 0..most {
                time += 1.0 / 60.0;
                let start = std::time::Instant::now();
                let input = egui::RawInput { screen_rect: Some(area), time: Some(time), ..Default::default() };
                let ctx = app.ctx.clone();
                let mut output = ctx.run_ui(input, |ui| {
                    app.timeline(ui, area.with_max_y(800.0 - app.room), app.room);
                    app.room = app.composer(ui, area);
                });
                output.textures_delta.clear();
                let wait = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
                drop(ctx.tessellate(output.shapes, 1.0));
                let took = start.elapsed().as_secs_f64() * 1000.0;
                (all, worst, count) = (all + took, worst.max(took), count + 1);
                if wait > std::time::Duration::from_millis(20) {
                    break;
                }
            }
            println!("{name}: {count} pictures, {all:.1} ms, each {:.2} ms, slowest {worst:.2} ms", all / count as f64);
        };
        run(&mut app, "first", 30);
        let put = |app: &mut App, sequence: u64, item: Value| {
            let event = json!({ "type": "turn-item.updated", "payload": item });
            assert!(app.conversation.apply(json!({ "kind": "event", "sequence": sequence, "event": event })).is_ok());
        };
        let run_event = json!({ "id": "r", "ordinal": 9, "status": "completed", "startedAt": "2026-01-01T00:00:00.000Z", "completedAt": "2026-01-01T00:00:09.000Z" });
        let event = json!({ "type": "run.updated", "payload": run_event });
        assert!(app.conversation.apply(json!({ "kind": "event", "sequence": 2, "event": event })).is_ok());
        put(
            &mut app,
            3,
            json!({ "id": "q", "runId": "r", "ordinal": 5_000, "type": "user_message", "status": "completed", "text": "go" }),
        );
        for call in 0..100 {
            put(
                &mut app,
                4 + call,
                json!({ "id": format!("c{call}"), "runId": "r", "ordinal": 5_001 + call, "type": if call % 2 == 0 { "assistant_message" } else { "command_execution" },
                "status": "completed", "input": "ls", "text": "Let me look at that part first." }),
            );
        }
        put(
            &mut app,
            200,
            json!({ "id": "z", "runId": "r", "ordinal": 6_000, "type": "assistant_message", "status": "completed", "text": "Done" }),
        );
        run(&mut app, "work arrives", 60);
        app.toggle("r");
        run(&mut app, "a fold of 100 rows opens", 60);
        app.toggle("r");
        run(&mut app, "it closes", 60);
        for (number, letters) in [(0u64, 1_600), (1, 20_000)] {
            let text = "Some **bold** words and `code` in a reply that goes on. ".repeat(letters / 50) + "\n\n";
            let paragraphs = text.as_bytes().chunks(700).map(|part| String::from_utf8_lossy(part).into_owned());
            let text = paragraphs.collect::<Vec<_>>().join("\n\n");
            put(
                &mut app,
                300 + number,
                json!({ "id": format!("n{number}"), "ordinal": 7_000 + number, "type": "assistant_message", "status": "completed", "text": text }),
            );
            run(&mut app, &format!("a reply of {letters} letters"), 600);
        }
        app.stored.set_draft("a", "one\ntwo\nthree\nfour\nfive\nsix".into());
        run(&mut app, "the box grows", 60);
        run(&mut app, "at rest", 30);
    }

    #[test]
    fn only_files_here_are_pictures_of_a_reply() {
        let text = "![a](C:/My%20files/a.png)\n\n![b](~/b.JPG) ![c](out/c.webp)\n\n![d](https://x.example/d.png) \
                    ![e](//x.example/e.png) ![f](f.txt) [g](g.png)";
        let paths: Vec<_> = pictures_of(text, "C:\\Users\\me").into_iter().map(|(_, path)| path).collect();
        assert_eq!(paths, ["C:/My files/a.png", "C:/Users/me/b.JPG", "out/c.webp"]);
    }

    #[test]
    fn a_reply_shows_its_pictures() {
        let (mut app, mut wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let text = "Look:\n\n![Design](C:/out/one.png)\n\nDone.";
        let item =
            json!({ "id": "reply", "ordinal": 0, "type": "assistant_message", "status": "completed", "text": text });
        let thread = json!({ "id": "a", "projectId": "p", "lineage": {} });
        let projection = json!({ "thread": thread, "turnItems": [item] });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        draw_at(&mut app, 0.0, vec![]);
        let (_, asked) = wire.asked("assets.createUrl");
        let wanted = json!({ "_tag": "media-file", "threadId": "a", "path": "C:/out/one.png" });
        assert_eq!(asked["resource"], wanted);
        let loading = app.timeline.documents["reply"].2.pictures(Pos2::ZERO)[0].0.size();
        assert_eq!(loading, vec2(256.0, 192.0));

        let picture = || Ok(egui::ColorImage::filled([960, 400], Color32::RED));
        app.pictures.load_with(&app.ctx, shown_key("reply", "C:/out/one.png"), picture);
        for _ in 0..500 {
            app.pictures.take_loaded(&app.ctx);
            if app.pictures.loading() == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        draw_at(&mut app, 1.0, vec![]);
        let document = &app.timeline.documents["reply"].2;
        assert_eq!(document.pictures(Pos2::ZERO)[0].0.size(), vec2(480.0, 200.0));
        // Switching away and back keeps the loaded picture ready.
        app.pictures.clear();
        assert!(matches!(app.pictures.get(&shown_key("reply", "C:/out/one.png")), Some(Picture::Ready(_))));

        // A click makes it large, so the mouse is a hand over all of it. Windows has no magnifier.
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let hands = (0..35u8).filter(|step| {
            let events = vec![egui::Event::PointerMoved(pos2(500.0, f32::from(*step) * 20.0))];
            let time = Some(2.0 + f64::from(*step));
            let input = egui::RawInput { screen_rect: Some(area), time, events, ..Default::default() };
            let mut output = app.ctx.clone().run_ui(input, |ui| app.timeline(ui, area.with_max_y(700.0), 100.0));
            output.textures_delta.clear();
            output.platform_output.cursor_icon == egui::CursorIcon::PointingHand
        });
        assert!(hands.count() >= 9);
    }

    #[test]
    fn pictures_that_an_agent_looked_at_stand_below_their_line() {
        let read = |path: &str| json!({ "toolName": "Read", "title": "Read", "input": { "file_path": path } });
        let mut kept = read("/w/one.png");
        kept["outputPictures"] = json!(2);
        let calls = [
            ("command_execution", json!({ "input": "ls" })),
            ("dynamic_tool", kept),
            ("dynamic_tool", read("/w/app.rs")),
            ("dynamic_tool", read("/w/two.jpg")),
            ("dynamic_tool", read("//server/three.jpg")),
        ];
        let (mut app, mut wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        app.conversation = conversation("running", &calls);
        app.conversation.loaded = true;
        let mut opened = HashSet::new();
        let strip = |items: &[usize], inset| Row::Seen { items: items.to_vec(), inset };
        assert_eq!(rows(&app.conversation, &opened)[1], strip(&[1, 3], false));
        opened.insert("group:i0".into());
        let all = rows(&app.conversation, &opened);
        assert!(all.contains(&strip(&[1], true)) && all.contains(&strip(&[3], true)), "{all:?}");

        draw_at(&mut app, 0.0, vec![]);
        let asked: Vec<Value> = (0..3).map(|_| wire.asked("assets.createUrl").1["resource"].clone()).collect();
        assert_eq!((&asked[0]["_tag"], &asked[0]["itemId"]), (&json!("tool-output-image"), &json!("i1")));
        assert_eq!(asked[1]["index"], 1);
        assert_eq!((&asked[2]["_tag"], &asked[2]["path"]), (&json!("media-file"), &json!("/w/two.jpg")));
        // A picture that is gone takes no room.
        assert_eq!(app.pictures_seen(&[1, 3]).len(), 3);
        app.pictures.fail(&format!("{SMALL}i3//w/two.jpg"), "Gone.".into());
        assert_eq!(app.pictures_seen(&[3]), []);
    }

    #[test]
    fn the_text_of_a_picture_is_not_shown() {
        let size = json!({ "originalWidth": 1400, "originalHeight": 900 });
        let file = json!({ "base64": "AAAA", "type": "image/png", "dimensions": size });
        let mut read = json!({ "output": { "type": "image", "file": file } });
        without_pictures(&mut read);
        assert_eq!(read["output"], "1400 × 900");
        let blocks = json!([{ "type": "text", "text": "Done" }, { "type": "image", "data": "AAAA" }]);
        let mut shot = json!({ "output": { "content": blocks } });
        without_pictures(&mut shot);
        assert_eq!(shot["output"], "Done");
        let mut words = json!({ "output": "plain" });
        without_pictures(&mut words);
        assert_eq!(words["output"], "plain");
    }

    #[test]
    fn gallery_follows_messages_and_skips_non_images_and_remote_links() {
        let (mut app, _wire) = crate::app::fake::window();
        let items = json!([
        {"id":"u","ordinal":0,"type":"user_message","status":"completed","text":"Photos","attachments":[{"type":"image","id":"one"},{"type":"file","id":"skip"},{"type":"image","id":"two"}]},
        {"id":"r","ordinal":1,"type":"assistant_message","status":"completed","text":"![a](C:/out/a.png)\n\n![external](https://example.org/b.jpg)"}
        ]);
        let projection = json!({"thread":{"id":"a","projectId":"p","lineage":{}},"turnItems":items});
        let _ = app.conversation.apply(json!({"kind":"snapshot","snapshotSequence":1,"projection":projection}));
        app.open_chat_photo("attachment:two".into());
        let keys: Vec<_> = app.timeline.gallery.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["attachment:one", "attachment:two", "attachment:r/C:/out/a.png"]);
        assert_eq!(app.timeline.gallery[2].1["threadId"], "a");
    }

    #[test]
    fn pictures_far_from_the_screen_are_not_kept() {
        let (mut app, mut frame) = window(200);
        for (place, item) in app.conversation.items.iter_mut().enumerate() {
            let file = json!({ "type": "image", "id": place.to_string() });
            item.more.insert("attachments".into(), json!([file]));
            app.pictures.fail(&picture_key(&file), "Not here.".into());
        }
        app.pictures.fail("/p\nof a file.png", "Not here.".into());
        app.enlarged = Some((format!("{ATTACHED}0"), false));
        frame(&mut app, 0.0);
        assert!((3..60).contains(&app.pictures.count()), "{}", app.pictures.count());
        assert!(app.pictures.get(&format!("{ATTACHED}0")).is_some() && app.pictures.get("/p\nof a file.png").is_some());
    }

    #[test]
    fn only_what_is_near_the_screen_is_laid_out() {
        let (mut app, mut frame) = window(1_000);
        frame(&mut app, 0.0);
        let end = |app: &App| app.timeline.total + END - 800.0 - app.timeline.offset;
        assert!(end(&app).abs() < 1.0 && app.timeline.documents.len() < 30);
        // A reply that grows keeps the end on the screen.
        let change = json!({ "kind": "text-delta", "target": "turn-item", "id": "assistant_message-999", "offset": 0, "chunk": "- more\n".repeat(200), "sequence": 2 });
        assert!(app.conversation.apply(change).is_ok());
        frame(&mut app, 0.0);
        assert!(end(&app).abs() < 1.0);
        // What opens at the end leaves the line that was clicked where it is.
        let before = app.timeline.offset;
        app.toggle("r");
        let more = json!({ "kind": "text-delta", "target": "turn-item", "id": "assistant_message-999", "offset": 1400, "chunk": "- more\n".repeat(50), "sequence": 3 });
        assert!(app.conversation.apply(more).is_ok());
        // It is written out while it stays there.
        for _ in 0..90 {
            frame(&mut app, 0.0);
            assert!((app.timeline.offset - before).abs() < 1.0);
        }
        assert!(end(&app) > 100.0 && app.timeline.writing.is_empty());
        app.timeline.goto = Some("user_message-500".into());
        frame(&mut app, 0.0);
        let down = |app: &App| app.timeline.turns[500].top - app.timeline.offset;
        assert!((down(&app) - 24.0).abs() < 1.0);
        for step in 0..400 {
            frame(&mut app, if step < 200 { 60.0 } else { 0.0 });
        }
        // The rows above were thought to be higher or lower, and the person sees nothing of that.
        assert!((down(&app) - 24.0 - 12_000.0).abs() < 2.0, "{}", down(&app));
        assert!(app.timeline.documents.len() < 80);
        // Older messages, and the same thread later, leave what the person reads where it is.
        let first = app.timeline.turns.iter().find(|turn| turn.top > app.timeline.offset).unwrap();
        let (item, down) = (first.item, first.top - app.timeline.offset);
        let older = json!([{ "item": { "id": "old", "type": "user_message", "text": "Long ago" } }]);
        app.conversation.add_older(json!({ "items": older }));
        app.timeline = Timeline::at(app.timeline.place.take());
        frame(&mut app, 0.0);
        let same = app.timeline.turns.iter().find(|turn| turn.item == item + 1).unwrap();
        assert!((same.top - app.timeline.offset - down).abs() < 1.0);
        // Who sends a message wants to see it.
        app.stored.set_draft("a", "go on".into());
        app.send(false);
        frame(&mut app, 0.0);
        assert!(end(&app).abs() < 1.0);
    }
}
