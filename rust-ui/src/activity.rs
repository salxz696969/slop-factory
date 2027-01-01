//! The page that shows what the activity log holds: time per project, thread and panel.

use crate::actions::Question;
use crate::app::App;
use crate::clock;
use crate::composer::button;
use crate::mascot::Scene;
use crate::pages::pair;
use crate::theme::{self, sm, xs};
use chrono::{Local, TimeZone};
use eframe::egui::{self, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;
use std::collections::BTreeMap;

const SHOWN: usize = 6;
const SHOWN_TIMES: usize = 12;
/// Two times in one place are one when less than this lies between them.
const JOIN: i64 = 5 * 60_000;

#[derive(Default)]
struct Summary {
    seconds: i64,
    messages: usize,
    finished: usize,
    projects: BTreeMap<String, i64>,
    threads: BTreeMap<String, i64>,
    panels: BTreeMap<String, i64>,
    commands: BTreeMap<(String, String), i64>,
    sites: BTreeMap<String, i64>,
    times: Vec<Time>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Time {
    start: i64,
    end: i64,
    project: Option<String>,
    page: Option<String>,
    thread: Option<String>,
    panels: Vec<String>,
    seconds: i64,
    messages: usize,
}

fn summary(events: &[Value]) -> Summary {
    let mut sum = Summary::default();
    let mut sent = Vec::new();
    let mut events: Vec<_> =
        events.iter().filter_map(|event| Some((clock::parse(event["at"].as_str()?)?, event))).collect();
    // The windows and the server write to one log, so its lines are only nearly in order.
    events.sort_by_key(|(at, _)| *at);
    for (at, event) in events {
        let text = |name: &str| event[name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        match event["type"].as_str() {
            Some("time") => {
                let seconds = event["seconds"].as_i64().unwrap_or(0);
                let (project, thread, panel, page) = (text("project"), text("threadId"), text("panel"), text("page"));
                sum.seconds += seconds;
                for (all, name) in
                    [(&mut sum.projects, &project), (&mut sum.threads, &thread), (&mut sum.panels, &panel)]
                {
                    if let Some(name) = name {
                        *all.entry(name.clone()).or_default() += seconds;
                    }
                }
                let start = at - seconds * 1000;
                let same = |last: &&mut Time| {
                    (&last.thread, &last.project, &last.page) == (&thread, &project, &page) && start - last.end < JOIN
                };
                if let Some(last) = sum.times.last_mut().filter(same) {
                    last.end = last.end.max(at);
                    last.seconds += seconds;
                    last.panels.extend(panel.filter(|panel| !last.panels.contains(panel)));
                } else {
                    let panels = panel.into_iter().collect();
                    sum.times.push(Time { start, end: at, project, page, thread, panels, seconds, messages: 0 });
                }
            }
            Some("message") => sent.push((at, text("threadId"))),
            Some("thread") if event["action"] == "finished" => sum.finished += 1,
            Some("command") => {
                let key = (text("name").unwrap_or_default(), text("keys").unwrap_or_default());
                *sum.commands.entry(key).or_default() += 1;
            }
            Some("site") => *sum.sites.entry(text("host").unwrap_or_default()).or_default() += 1,
            _ => {}
        }
    }
    sum.messages = sent.len();
    for time in &mut sum.times {
        let within =
            |(at, thread): &&(i64, Option<String>)| *thread == time.thread && (time.start..=time.end).contains(at);
        time.messages = sent.iter().filter(within).count();
    }
    sum.times.retain(|time| time.seconds >= 60 || time.messages > 0);
    sum.times.reverse();
    sum
}

/// The most first.
fn most<K: Ord>(all: &BTreeMap<K, i64>) -> Vec<(&K, i64)> {
    let mut all: Vec<_> = all.iter().map(|(name, count)| (name, *count)).collect();
    all.sort_by_key(|(_, count)| -count);
    all
}

fn plain(name: &str) -> String {
    let words = name.split(['-', '.', ':']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

fn place_name(name: &str) -> String {
    match name {
        "activity" => "Activity and ideas".into(),
        "diff" => "Changes".into(),
        "repo" => "Repo".into(),
        _ => plain(name),
    }
}

fn command_name(name: &str) -> String {
    let known = match name {
        "layout.chat" => "Show or hide the chat",
        "composer.context" => "Choose the size of the context window",
        "composer.compact" => "Compact the chat",
        "tip.open" => "Follow a tip",
        "tips.toggle" => "Turn tips on or off",
        "layout.browser" => "Browser",
        "layout.files" => "Files",
        "layout.diff" => "Changes",
        "repo.toggle" => "Repo",
        "layout.fullScreen" => "Full screen",
        "layout.chatWider" => "Make the chat wider",
        "layout.chatNarrower" => "Make the chat narrower",
        "layout.terminalTaller" => "Make the terminal taller",
        "layout.terminalShorter" => "Make the terminal shorter",
        "idea.write" | "idea" => "Write down an idea",
        "side-chat" => "Start a side chat",
        "shell-command" => "Run a command with !",
        "workspace.focusNext" => "Focus Next Workspace Area",
        "workspace.focusPrevious" => "Focus Previous Workspace Area",
        "composer.sendAlternate" => "Composer: Opposite Queue or Steer Action",
        "composer.sendBackground" => "Composer: Start in Background",
        "composer.sendAndNewThread" => "Composer: Send and Start New Thread",
        "composer.sendAndNextThread" => "Composer: Send and Go to Next Thread",
        "composer.dictation" => "Composer: Start or Finish Dictation",
        "thread.steerQueuedMessage" => "Queue: Send First Queued Message",
        "thread.editQueuedMessage" => "Queue: Edit Last Queued Message",
        "thread.copyReference" => "Copy Link: Right Panel or Thread",
        "thread.toggleRead" => "Thread: Toggle Read/Unread",
        "thread.settle" => "Thread: Move to Archive",
        "usage.open" => "Usage: Toggle",
        "usage.period.day" => "Usage: Period: Past 24h",
        "usage.period.week" => "Usage: Period: 7 days",
        "usage.period.month" => "Usage: Period: 30 days",
        "usage.period.quarter" => "Usage: Period: 90 days",
        "view.reopenClosed" => "Reopen Closed Tab",
        "preview.focusUrl" => "Preview: Focus URL",
        "preview.find" => "Preview: Find on Page",
        // The names of the web app stay for what it has too.
        _ if name.starts_with("layout.") || name.starts_with("thread.first") => {
            return crate::commands::name_of(name).map_or_else(|| plain(name), str::to_owned);
        }
        _ if name.contains('.') => return name.split('.').map(titled).collect::<Vec<_>>().join(": "),
        _ => return plain(name),
    };
    known.into()
}

/// "toggleMaximized" as "Toggle Maximized".
fn titled(part: &str) -> String {
    let mut words = String::new();
    let mut before = ' ';
    for letter in part.chars() {
        let letter = if matches!(letter, '-' | '_') { ' ' } else { letter };
        if letter.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit()) {
            words.push(' ');
        }
        if before == ' ' {
            words.extend(letter.to_uppercase())
        } else {
            words.push(letter)
        }
        before = letter;
    }
    words
}

/// How long, as in "2h 5m".
fn long(seconds: i64) -> String {
    let minutes = (seconds + 30) / 60;
    match (seconds, minutes / 60, minutes % 60) {
        (0, ..) => "0m".into(),
        (1..60, ..) => "under 1m".into(),
        (_, 0, minutes) => format!("{minutes}m"),
        (_, hours, 0) => format!("{hours}h"),
        (_, hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

fn from_to(start: i64, end: i64, week: bool) -> String {
    let at = |time: i64| Local.timestamp_millis_opt(time).single().unwrap_or_default();
    let (start, end) = (at(start), at(end));
    let day = if week { start.format("%a ").to_string() } else { String::new() };
    let first = if start.format("%p").to_string() == end.format("%p").to_string() { "%-I:%M" } else { "%-I:%M %p" };
    if start.format("%H:%M").to_string() == end.format("%H:%M").to_string() {
        return format!("{day}{}", end.format("%I:%M %p"));
    }
    format!("{day}{} – {}", start.format(first), end.format("%-I:%M %p"))
}

fn title(ui: &Ui, at: egui::Pos2, words: &str) {
    xs(theme::muted()).weight(500.0).label(ui, at, words);
}

/// Names with how much time each took. Gives where the list ends.
fn bars(ui: &Ui, at: egui::Pos2, width: f32, words: &str, rows: &[(String, i64)]) -> f32 {
    let painter = ui.painter();
    title(ui, at, words);
    let whole = rows.first().map_or(1, |(_, seconds)| *seconds).max(1) as f32;
    let mut y = at.y + 28.0;
    for (name, seconds) in rows.iter().take(SHOWN) {
        let id = ui.scope_id().with(("activity bars", words, name));
        sm(theme::text()).selectable(ui, pos2(at.x, y), name, width - 90.0, id);
        let time = xs(theme::text()).lay(painter, &long(*seconds), 80.0);
        theme::selectable(ui, pos2(at.x + width - time.size().x, y + 3.0), time, theme::text(), id.with("time"));
        let track = Rect::from_min_size(pos2(at.x, y + 24.0), vec2(width, 4.0));
        theme::fill(painter, track, 2.0, theme::popup_control());
        theme::fill(painter, track.with_max_x(track.left() + width * *seconds as f32 / whole), 2.0, theme::primary());
        y += 36.0;
    }
    y
}

fn commands(ui: &Ui, at: egui::Pos2, width: f32, all: &BTreeMap<(String, String), i64>) -> f32 {
    let painter = ui.painter();
    title(ui, at, "Shortcuts and commands");
    let mut y = at.y + 28.0;
    for ((name, keys), count) in most(all).into_iter().take(SHOWN) {
        let id = ui.scope_id().with(("activity command", name, keys));
        let keys = xs(theme::muted()).lay(painter, keys, 120.0);
        let room = width - 56.0 - keys.size().x;
        sm(theme::text()).selectable(ui, pos2(at.x, y), &command_name(name), room, id);
        theme::selectable(
            ui,
            pos2(at.x + width - 44.0 - keys.size().x, y + 3.0),
            keys,
            theme::muted(),
            id.with("keys"),
        );
        let count = sm(theme::text()).lay(painter, &count.to_string(), 60.0);
        theme::selectable(ui, pos2(at.x + width - count.size().x, y), count, theme::text(), id.with("count"));
        y += 28.0;
    }
    y
}

impl App {
    fn known_title(&self, id: &str) -> String {
        self.shell.threads.get(id).map_or_else(|| "An older thread".into(), |thread| thread.title.clone())
    }

    fn times(&mut self, ui: &mut Ui, at: egui::Pos2, width: f32, times: &[Time]) -> f32 {
        let painter = ui.painter().clone();
        title(ui, at, "Timeline");
        let mut y = at.y + 28.0;
        let shown = if self.pages.all_times { times.len() } else { SHOWN_TIMES };
        for (index, time) in times.iter().take(shown).enumerate() {
            let id = ui.scope_id().with(("activity time", time.start, index));
            let when = from_to(time.start, time.end, self.pages.week);
            xs(theme::muted()).selectable(ui, pos2(at.x, y + 2.0), &when, 152.0, id.with("when"));
            let name = match (&time.page, &time.thread) {
                (Some(page), _) => place_name(page),
                (_, Some(thread)) => self.known_title(thread),
                _ => "New thread".into(),
            };
            sm(theme::text()).selectable(ui, pos2(at.x + 160.0, y), &name, width - 250.0, id);
            let mut about: Vec<String> = time.project.iter().cloned().collect();
            about.extend(time.panels.iter().map(|panel| place_name(panel)));
            about.extend((time.messages > 0).then(|| format!("Messages: {}", time.messages)));
            xs(theme::muted()).selectable(
                ui,
                pos2(at.x + 160.0, y + 20.0),
                &about.join(" · "),
                width - 250.0,
                id.with("about"),
            );
            let took = xs(theme::text()).lay(&painter, &long(time.seconds), 80.0);
            theme::selectable(ui, pos2(at.x + width - took.size().x, y + 2.0), took, theme::text(), id.with("took"));
            y += 44.0;
        }
        if times.len() > shown {
            let place = Rect::from_min_size(pos2(at.x, y), vec2(68.0, 24.0));
            if button(ui, place, "Show all", "Show all times", false).clicked() {
                self.pages.all_times = true;
            }
            y += 32.0;
        }
        y
    }

    pub fn activity_page(&mut self, ui: &mut Ui, area: Rect) {
        let sum = match &self.pages.events {
            None => return crate::light::loading(ui, area, "Loading your activity…"),
            Some(Err(_)) => {
                let words = "Close this page and open it again.";
                crate::mascot::state(ui, area, Scene::Oops, "Your activity could not be read", words);
                return;
            }
            Some(Ok(events)) => summary(events),
        };
        let width = (area.width() - 60.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let mut again = false;
        egui::ScrollArea::vertical().id_salt("activity").auto_shrink(false).show(&mut inside, |ui| {
            let top = ui.max_rect().top();
            let painter = ui.painter().clone();
            sm(theme::text()).size(36.0, 40.0).weight(600.0).label(ui, pos2(left, top + 24.0), &long(sum.seconds));
            let line = format!("Messages sent: {} · Threads finished: {}", sum.messages, sum.finished);
            xs(theme::muted()).label(ui, pos2(left, top + 68.0), &line);
            again = pair(ui, left + width, top + 24.0, ["Today", "This week"], &mut self.pages.week);
            let mut y = top + 116.0;
            if sum.seconds == 0 && sum.messages == 0 && sum.finished == 0 {
                let place = Rect::from_min_size(pos2(left, y), vec2(width, 280.0));
                let words = "The app writes down what you do as you use it.";
                crate::mascot::state(ui, place, Scene::Chart, "Nothing here yet", words);
                y += 290.0;
            } else {
                let half = (width - 32.0) / 2.0;
                let name = |all: &BTreeMap<String, i64>, name: &dyn Fn(&str) -> String| -> Vec<(String, i64)> {
                    most(all).into_iter().map(|(key, seconds)| (name(key), seconds)).collect()
                };
                let lists = [
                    ("Projects", name(&sum.projects, &str::to_owned)),
                    ("Threads", name(&sum.threads, &|id| self.known_title(id))),
                    ("Panels", name(&sum.panels, &place_name)),
                ];
                let mut row = y;
                let mut second = false;
                let mut place = |height: &dyn Fn(egui::Pos2) -> f32| {
                    let x = if second { left + half + 32.0 } else { left };
                    let end = height(pos2(x, row));
                    y = if second { y.max(end) } else { end };
                    if second {
                        row = y + 24.0;
                    }
                    second = !second;
                };
                for (words, rows) in lists.iter().filter(|(_, rows)| !rows.is_empty()) {
                    place(&|at| bars(ui, at, half, words, rows));
                }
                place(&|at| commands(ui, at, half, &sum.commands));
                y += 24.0;
                if !sum.sites.is_empty() {
                    title(ui, pos2(left, y), "Sites");
                    let sites: Vec<&str> =
                        most(&sum.sites).into_iter().take(12).map(|(name, _)| name.as_str()).collect();
                    let words = sm(theme::muted()).wrap(&painter, &sites.join(" · "), width);
                    let height = words.size().y;
                    theme::label(ui, pos2(left, y + 28.0), words, theme::muted());
                    y += 52.0 + height;
                }
                y = self.times(ui, pos2(left, y), width, &sum.times) + 24.0;
            }
            theme::rule(&painter, left, left + width, y, theme::border());
            let words =
                "This stays on your laptop. It never holds what you typed, what a page showed or a full web address. \
                 While tips are on, counts of the commands you use go to your own Claude or Codex account for tips, at \
                 most once a day. Nothing else does.";
            let words = xs(theme::muted()).wrap(&painter, words, 448.0);
            theme::label(ui, pos2(left, y + 17.0), words, theme::muted());
            let place = Rect::from_min_size(pos2(left + width - 95.0, y + 21.0), vec2(95.0, 24.0));
            let response = button(ui, place, "", "Delete the log", false);
            let words = xs(theme::error_text()).weight(500.0).lay(&painter, "Delete the log", 90.0);
            painter.galley(place.center() - words.size() / 2.0, words, theme::error_text());
            if response.clicked() {
                self.question = Some(Question::DeleteLog);
            }
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, y + 80.0)), Sense::hover());
        });
        if again {
            self.load_activity();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commands_have_the_names_of_the_web_app() {
        assert_eq!(command_name("commandPalette.toggle"), "Command Palette: Toggle");
        assert_eq!(command_name("rightPanel.toggleMaximized"), "Right Panel: Toggle Maximized");
        assert_eq!(command_name("thread.settle"), "Thread: Move to Archive");
        assert_eq!(command_name("my-command"), "My command");
    }

    #[test]
    fn times_close_together_are_one() {
        let time = |at: &str, panel: &str| json!({ "type": "time", "at": at, "seconds": 60, "project": "a", "threadId": "t", "panel": panel });
        let sum = summary(&[
            time("2026-01-01T10:20:00Z", "chat"),
            json!({ "type": "message", "at": "2026-01-01T10:00:30Z", "threadId": "t" }),
            time("2026-01-01T10:03:00Z", "files"),
            time("2026-01-01T10:01:00Z", "chat"),
        ]);
        assert_eq!((sum.seconds, sum.messages, sum.times.len()), (180, 1, 2));
        assert_eq!((sum.times[1].messages, sum.times[1].panels.as_slice()), (1, &["chat".into(), "files".into()][..]));
        assert_eq!((long(180), long(59), long(7500)), ("3m".into(), "under 1m".into(), "2h 5m".into()));
    }
}
