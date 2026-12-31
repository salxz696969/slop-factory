//! The page about T3 Code: what its new releases brought, and what of it the owner wants to have rewritten in
//! Rust. The server reads and sends (`rust/src/extra/upstream`). All words of a review come from outside, so
//! they are drawn as plain text, open only addresses of T3 Code on GitHub and never go to an agent.

use crate::app::{App, Page};
use crate::clock;
use crate::composer::button;
use crate::log::Answer;
use crate::mascot::Scene;
use crate::motion;
use crate::pages::Sheet;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Id, Rect, Sense, Ui, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

/// What was rewritten and is in this program. Built in, so it is true for the program that runs.
static TAKEN: LazyLock<HashSet<String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../upstream-taken.json")).expect("a list of ids"));

const LOOK: i64 = 10 * 60_000;
const LOOK_WHILE_OPEN: i64 = 5_000;
const LOOK_WHILE_BUSY: i64 = 1_000;
const GAP: f32 = 8.0;
const INSET: f32 = 16.0;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Review {
    checked_at: String,
    reviewed: String,
    releases: Vec<Release>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Release {
    version: String,
    date: String,
    url: String,
    verdict: String,
    items: Vec<Item>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Item {
    id: String,
    title: String,
    what: String,
    why: String,
    advice: String,
    size: String,
    commits: Vec<String>,
}

/// Something about one item: the choice of the owner, or how far the work is.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Word {
    id: String,
    state: String,
    note: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Known {
    review: Option<Review>,
    choices: Vec<Word>,
    waiting: Vec<String>,
    progress: Vec<Word>,
    new: bool,
    busy: bool,
    refused: Option<String>,
    review_trouble: Option<String>,
    send_trouble: Option<String>,
    progress_trouble: Option<String>,
}

#[derive(Default)]
pub struct Upstream {
    known: Option<Arc<Known>>,
    failed: bool,
    looked: Option<i64>,
    /// Choices without an answer. Until it comes the page shows what was clicked.
    choosing: usize,
    /// Groups that are not as they were at first, by release and name.
    turned: HashSet<(String, &'static str)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Open,
    Queued,
    Working,
    Ready,
    Failed,
    Taken,
    Dismissed,
}

impl Known {
    /// Where an item is, and what the other side wrote about it.
    fn stage(&self, id: &str, taken: &HashSet<String>) -> (Stage, &str) {
        if taken.contains(id) {
            return (Stage::Taken, "");
        }
        if let Some(word) = self.progress.iter().find(|it| it.id == id) {
            let stage = match word.state.as_str() {
                "ready" => Stage::Ready,
                "failed" => Stage::Failed,
                _ => Stage::Working,
            };
            return (stage, &word.note);
        }
        let choice = self.choices.iter().find(|it| it.id == id);
        let stage = match choice.map(|it| it.state.as_str()) {
            Some("queued") => Stage::Queued,
            Some("dismissed") => Stage::Dismissed,
            _ => Stage::Open,
        };
        (stage, "")
    }

    /// The line about GitHub, when there is something to say. The first that matters.
    fn trouble(&self) -> Option<&'static str> {
        let send = self.send_trouble.as_deref();
        if send == Some("newer") {
            return Some("A newer version of this app wrote the queue, so this one sends nothing.");
        }
        if !self.waiting.is_empty() {
            return Some(match send {
                _ if self.busy => "Sending your choices…",
                Some("offline") => {
                    "Your choices are not sent yet: GitHub cannot be reached. They go out later by themselves."
                }
                Some("refused") => {
                    "Your choices are not sent yet: Git on this computer may not write to the repo. Sign in with a push, then open this page again."
                }
                Some(_) => "Your choices are not sent yet: Git could not do it. They go out later by themselves.",
                None => "Your choices are not sent yet.",
            });
        }
        match (self.review_trouble.as_deref(), self.progress_trouble.as_deref()) {
            _ if self.busy => None,
            (Some("offline"), _) => Some("GitHub cannot be reached. This is what was known the last time."),
            (Some("newer"), _) => Some("The newest review needs a newer version of this app. This is the one before."),
            (Some(_), _) => Some("The newest review could not be read. This is the one before."),
            (None, Some(_)) => Some("How far the work is could not be read. This is what was known the last time."),
            (None, None) => None,
        }
    }

    fn choose(&mut self, id: &str, state: Option<&str>) {
        self.choices.retain(|it| it.id != id);
        if let Some(state) = state {
            self.choices.push(Word { id: id.into(), state: state.into(), note: String::new() });
        }
        self.waiting.retain(|it| it != id);
        self.waiting.push(id.into());
        self.busy = true;
    }
}

/// The address of a change or a release, only when it belongs to T3 Code on GitHub.
fn address_of(named: &str) -> Option<String> {
    if (7..=40).contains(&named.len()) && named.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Some(format!("https://github.com/pingdotgg/t3code/commit/{named}"));
    }
    let url = url::Url::parse(named).ok()?;
    let mut path = url.path_segments()?;
    let ours = url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && path.next().is_some_and(|it| it.eq_ignore_ascii_case("pingdotgg"))
        && path.next().is_some_and(|it| it.eq_ignore_ascii_case("t3code"));
    ours.then(|| url.into())
}

fn open(ui: &Ui, url: String) {
    // As a link in a chat: here, or with a key held in the browser of the computer.
    let new_tab = ui.input(|input| input.modifiers.any());
    ui.ctx().open_url(egui::OpenUrl { url, new_tab });
}

/// Puts things beside each other, and below when there is no more room.
struct Flow {
    left: f32,
    right: f32,
    next: f32,
    top: f32,
}

impl Flow {
    const LINE: f32 = 28.0;

    fn place(&mut self, width: f32) -> Rect {
        if self.next > self.left && self.next + width > self.right {
            (self.next, self.top) = (self.left, self.top + Self::LINE + GAP);
        }
        let rect = Rect::from_min_size(pos2(self.next, self.top), vec2(width, Self::LINE));
        self.next += width + GAP;
        rect
    }

    fn button(&mut self, ui: &Ui, words: &str, name: &str) -> bool {
        let wide = sm(theme::text()).weight(500.0).lay(ui.painter(), words, 300.0).size().x;
        let rect = self.place(wide + 24.0);
        button(ui, rect, words, name, false).clicked()
    }

    fn link(&mut self, ui: &Ui, words: &str, address: String, id: Id) {
        let galley = xs(theme::link()).weight(500.0).lay(ui.painter(), words, 300.0);
        let rect = self.place(galley.size().x + 8.0);
        let response = ui.interact(rect, id, Sense::click());
        let color = motion::blend(theme::link(), theme::text(), motion::lit(ui, &response, response.hovered()));
        let at = pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley_with_override_text_color(at, galley, color);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&address).clicked() {
            open(ui, address);
        }
    }
}

/// What a click asks for: an item, and its new state.
type Click = Option<(String, Option<&'static str>)>;

/// One item of a release. Gives how high it is.
fn card(ui: &mut Ui, place: Rect, item: &Item, (stage, note): (Stage, &str), chooses: bool, click: &mut Click) -> f32 {
    let painter = ui.painter().clone();
    let frame = painter.add(egui::Shape::Noop);
    let (left, width) = (place.left() + INSET, place.width() - INSET * 2.0);
    let mut y = place.top() + 12.0;
    let mut line = 0;
    let mut write = |look: theme::Type, words: &str, room: f32, after: f32| {
        if !words.is_empty() {
            let words = look.wrap(&painter, words, room);
            let height = words.size().y;
            let id = ui.scope_id().with(("upstream item", &item.id, line));
            theme::selectable(ui, pos2(left, y), words, look.color, id);
            line += 1;
            y += height + after;
        }
    };
    let size = match item.size.as_str() {
        "small" => "Small job",
        "medium" => "Medium job",
        "large" => "Large job",
        _ => "",
    };
    let size = xs(theme::muted()).lay(&painter, size, 100.0);
    let aside = if size.size().x > 0.0 { size.size().x + 16.0 } else { 0.0 };
    theme::label(ui, pos2(place.right() - INSET - size.size().x, place.top() + 14.0), size, theme::muted());
    write(sm(theme::text()).weight(500.0), &item.title, width - aside, 4.0);
    write(sm(theme::text()), &item.what, width, 4.0);
    write(xs(theme::muted()).size(12.0, 18.0), &item.why, width, 4.0);
    let (color, words) = match stage {
        Stage::Open | Stage::Dismissed => (theme::muted(), ""),
        Stage::Queued => (theme::primary(), "In the queue"),
        Stage::Working => (theme::info_text(), "Being rewritten"),
        Stage::Ready => {
            (theme::info_text(), "Ready to try. Nothing is installed until you decide about a new version.")
        }
        Stage::Failed => (theme::error(), "Did not work"),
        Stage::Taken => (theme::info_text(), "In this app"),
    };
    if !words.is_empty() {
        let words = match note {
            "" => words.to_owned(),
            note => format!("{}. {note}", words.trim_end_matches('.')),
        };
        let words = xs(theme::text()).size(12.0, 18.0).wrap(&painter, &words, width - 16.0);
        painter.circle_filled(pos2(left + 4.0, y + 13.0), 4.0, color);
        let height = words.size().y;
        painter.galley(pos2(left + 16.0, y + 4.0), words, theme::text());
        y += height + 8.0;
    }
    let mut row = Flow { left, right: left + width, next: left, top: y + 6.0 };
    let mut choose = |state| *click = Some((item.id.clone(), state));
    match stage {
        Stage::Open if chooses => {
            if row.button(ui, "Rewrite in Rust", &format!("rewrite {}", item.id)) {
                choose(Some("queued"));
            }
            if row.button(ui, "Not for me", &format!("dismiss {}", item.id)) {
                choose(Some("dismissed"));
            }
        }
        Stage::Queued | Stage::Dismissed
            if chooses && row.button(ui, "Take back", &format!("take back {}", item.id)) =>
        {
            choose(None);
        }
        _ => {}
    }
    let links: Vec<String> = item.commits.iter().filter_map(|it| address_of(it)).collect();
    let many = links.len() > 1;
    for (number, address) in links.into_iter().enumerate() {
        let words = if many { format!("Change {}", number + 1) } else { "See the change".into() };
        row.link(ui, &words, address, ui.scope_id().with(("change", &item.id, number)));
    }
    let bottom = if row.next > row.left { row.top + Flow::LINE + 12.0 } else { y + 8.0 };
    let whole = place.with_max_y(bottom);
    painter.set(frame, egui::epaint::RectShape::filled(whole, 12.0, theme::popup_card()));
    whole.height()
}

/// The groups of a release: the name for the code, the words, and whether it is open at first.
const GROUPS: [(&str, &str, bool); 4] =
    [("worth", "Worth it", true), ("maybe", "Maybe", true), ("no", "Not needed", false), ("away", "Not for me", false)];

fn group_of(item: &Item, stage: Stage) -> &'static str {
    match (stage, item.advice.as_str()) {
        (Stage::Dismissed, _) => "away",
        // What was chosen or is done stays in sight, whatever the advice was.
        (Stage::Open, "no") => "no",
        (_, "worth") => "worth",
        (_, _) => "maybe",
    }
}

impl App {
    /// Whether a release was reviewed that the owner has not seen.
    pub fn has_upstream_news(&self) -> bool {
        self.upstream.known.as_ref().is_some_and(|known| known.new)
    }

    pub fn look_at_upstream(&mut self, opened: bool) {
        self.upstream.looked = Some(self.now);
        let body = json!({ "op": "look", "opened": opened });
        self.post_to("/api/upstream", body, |outcome| Some(Answer::Upstream(outcome)));
    }

    /// Asks the server what is new: seldom, and often while the page is open or something is on its way.
    pub fn follow_upstream(&mut self) {
        if self.is_nested() || !self.connected || !matches!(self.page, Page::Main) {
            return;
        }
        let shown = self.sheet == Some(Sheet::Upstream);
        let busy = self.upstream.known.as_ref().is_some_and(|known| known.busy);
        let wait = match (busy, shown) {
            (true, _) => LOOK_WHILE_BUSY,
            (_, true) => LOOK_WHILE_OPEN,
            _ => LOOK,
        };
        if self.upstream.looked.is_none_or(|at| !(0..wait).contains(&(self.now - at))) {
            self.look_at_upstream(false);
        }
        if busy || shown {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(wait as u64));
        }
    }

    pub fn hear_upstream(&mut self, outcome: Result<Value, String>, chose: bool) {
        if chose {
            self.upstream.choosing = self.upstream.choosing.saturating_sub(1);
            if outcome.is_err() {
                self.say("Your choice was not saved. Try it again.");
                self.upstream.looked = None;
            }
        }
        // An answer from before a click would take that click back for a moment.
        if self.upstream.choosing > 0 {
            return;
        }
        let known = outcome.ok().and_then(|answer| Known::deserialize(answer).ok());
        self.upstream.failed = known.is_none();
        let Some(known) = known else { return };
        match known.refused.as_deref() {
            Some("begun") => self.say("The work on this has begun, so it cannot be changed any more."),
            Some("newer") => {
                self.say("A newer version of this app wrote your choices, so this one does not change them.")
            }
            Some(_) => self.say("This is not in the list any more."),
            None => {}
        }
        if known.new && self.sheet == Some(Sheet::Upstream) {
            self.post_to("/api/upstream", json!({ "op": "seen" }), |outcome| Some(Answer::Upstream(outcome)));
        }
        self.upstream.known = Some(Arc::new(known));
    }

    fn choose_upstream(&mut self, id: &str, state: Option<&str>) {
        // Only the first window of the owner chooses.
        if self.is_guest {
            return;
        }
        let Some(known) = &mut self.upstream.known else { return };
        Arc::make_mut(known).choose(id, state);
        let body = json!({ "op": "choose", "id": id, "state": state });
        if self.post_to("/api/upstream", body, |outcome| Some(Answer::UpstreamChosen(outcome))).is_some() {
            self.upstream.choosing += 1;
        }
    }

    /// The line on the settings that opens the page. Gives where it ends.
    pub fn upstream_line(&mut self, ui: &Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter();
        let place = Rect::from_min_size(pos2(left, top), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        let title =
            sm(theme::text()).weight(500.0).label(ui, pos2(left + 17.0, top + 12.0), "T3 Code updates").rect.width();
        if self.has_upstream_news() {
            painter.circle_filled(pos2(left + 17.0 + title + 10.0, top + 22.0), 3.0, theme::primary());
        }
        let words = "What its new releases brought, and what of it to rewrite in Rust for this app.";
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(painter, words, width - 120.0);
        let bottom = top + 48.0 + words.size().y;
        theme::label(ui, pos2(left + 17.0, top + 35.0), words, theme::muted());
        painter.set(frame, egui::epaint::RectShape::filled(place.with_max_y(bottom), 12.0, theme::popup_card()));
        let middle = (top + bottom) / 2.0;
        let rect = Rect::from_min_size(pos2(left + width - 80.0, middle - 14.0), vec2(64.0, 28.0));
        if button(ui, rect, "Open", "open T3 Code updates", false).clicked() {
            self.open_sheet(Sheet::Upstream);
        }
        bottom
    }

    pub fn upstream_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 60.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let Some(known) = self.upstream.known.clone() else {
            if self.upstream.failed {
                let words = "Close this page and open it again.";
                crate::mascot::state(ui, area, Scene::Oops, "The updates could not be read", words);
            } else {
                crate::light::loading(ui, area, "Loading the updates…");
            }
            return;
        };
        let mut click = None;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt("upstream").auto_shrink(false).show(&mut inside, |ui| {
            let top = ui.max_rect().top();
            let mut y = self.upstream_head(ui, left, width, top + 24.0, &known);
            for release in known.review.iter().flat_map(|review| &review.releases) {
                y = self.release(ui, Rect::from_min_size(pos2(left, y), vec2(width, 0.0)), release, &known, &mut click);
            }
            let done = known.review.as_ref().is_some_and(|review| review.releases.iter().all(|it| it.items.is_empty()));
            if done && crate::look::current().mascot && area.height() > 320.0 {
                crate::mascot::paint(ui, pos2(area.center().x, y + 110.0), 180.0, Scene::Done);
                y += 200.0;
            }
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, y + 24.0)), Sense::hover());
        });
        if let Some((id, state)) = click {
            self.choose_upstream(&id, state);
        }
    }

    /// When T3 Code was looked at, whether anything is new, and what is wrong.
    fn upstream_head(&self, ui: &Ui, left: f32, width: f32, top: f32, known: &Known) -> f32 {
        let mut y = top;
        let mut write = |look: theme::Type, words: &str| {
            let words = look.wrap(ui.painter(), words, width);
            // An empty line keeps its room, so that nothing jumps when there is something to say.
            let height = words.size().y.max(look.line);
            theme::label(ui, pos2(left, y), words, look.color);
            y += height + 4.0;
        };
        match &known.review {
            None if known.busy => write(sm(theme::muted()), "Asking GitHub…"),
            None => write(
                sm(theme::text()),
                "No release of T3 Code was reviewed yet. The first review comes with the next one.",
            ),
            Some(review) => {
                if review.releases.iter().all(|it| it.items.is_empty()) {
                    write(sm(theme::text()), "There is nothing new from T3 Code.");
                }
                let when = match clock::parse(&review.checked_at) {
                    Some(at) => clock::ago_in_words(at, self.now),
                    None => review.checked_at.clone(),
                };
                let mut words = format!("T3 Code was last checked {when}");
                if !review.reviewed.is_empty() {
                    words = format!("{words}, up to {}", review.reviewed);
                }
                write(xs(theme::muted()), &(words + "."));
            }
        }
        write(xs(theme::muted()), known.trouble().unwrap_or_default());
        if self.is_guest {
            write(xs(theme::muted()), "Choose in the first window of the app.");
        }
        y + 12.0
    }

    /// One release with its groups. Gives where it ends.
    fn release(&mut self, ui: &mut Ui, place: Rect, release: &Release, known: &Known, click: &mut Click) -> f32 {
        let painter = ui.painter().clone();
        let (left, width) = (place.left(), place.width());
        let mut y = place.top();
        theme::rule(&painter, left, left + width, y, theme::border());
        y += 20.0;
        let name = sm(theme::text()).size(16.0, 24.0).weight(600.0);
        let mut end = left + name.fit(ui, pos2(left, y), &release.version, width - 160.0).rect.width() + 10.0;
        end += xs(theme::muted()).fit(ui, pos2(end, y + 5.0), &release.date, 120.0).rect.width() + 6.0;
        if let Some(address) = address_of(&release.url) {
            let rect = Rect::from_min_size(pos2(end, y), vec2(24.0, 24.0));
            let words = format!("Open {} on GitHub", release.version);
            let link = crate::bar::icon_control(ui, rect, &words, icons::EXTERNAL_LINK, 14.0, theme::muted());
            if link.on_hover_text(&address).clicked() {
                open(ui, address);
            }
        }
        y += 30.0;
        let words = sm(theme::muted()).wrap(&painter, &release.verdict, width);
        y += words.size().y + 14.0;
        theme::label(ui, pos2(left, y - words.size().y - 14.0), words, theme::muted());

        let items: Vec<_> = release.items.iter().map(|item| (item, known.stage(&item.id, &TAKEN))).collect();
        for (key, title, open_at_first) in GROUPS {
            let items: Vec<_> = items.iter().filter(|(item, stage)| group_of(item, stage.0) == key).collect();
            // Another width is another place for everything, and not a move.
            let id = Id::unique(("upstream", &release.version, key, width as i32));
            if items.is_empty() {
                continue;
            }
            let head = Rect::from_min_size(pos2(left, y), vec2(width, 28.0));
            let response = ui.interact(head, id.with("head"), Sense::click());
            let turned = (release.version.clone(), key);
            let mut is_open = open_at_first != self.upstream.turned.contains(&turned);
            if response.clicked() {
                is_open = !is_open;
                if !self.upstream.turned.remove(&turned) {
                    self.upstream.turned.insert(turned);
                }
            }
            let share = match open_at_first {
                true => motion::toward(ui.ctx(), id.with("fold"), f32::from(u8::from(is_open)), motion::FOLD),
                false => motion::shows(ui.ctx(), id.with("fold"), is_open, motion::FOLD),
            };
            let color = motion::blend(theme::muted(), theme::text(), motion::lit(ui, &response, response.hovered()));
            motion::chevron(&painter, pos2(left + 7.0, y + 14.0), 14.0, color, share);
            let wide = sm(color).weight(500.0).at(&painter, pos2(left + 20.0, y + 4.0), title);
            xs(theme::muted()).at(&painter, pos2(left + 28.0 + wide, y + 6.0), &items.len().to_string());
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
            y += 32.0;
            if share <= 0.0 {
                y += 4.0;
                continue;
            }
            let height = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(f32::INFINITY);
            let mut part = ui.new_child(egui::UiBuilder::new().max_rect(head.with_min_y(y)).id_salt(id));
            let shown = part.clip_rect().intersect(Rect::everything_below(y));
            part.set_clip_rect(if share < 1.0 {
                shown.with_max_y((y + height * share).min(shown.bottom()))
            } else {
                shown
            });
            part.multiply_opacity(share);
            let mut down = 0.0;
            for (item, (stage, note)) in items {
                let at = motion::toward(ui.ctx(), id.with(&item.id), down, motion::FOLD);
                let card_place = Rect::from_min_size(pos2(left, y + at), vec2(width, 0.0));
                let chooses = !self.is_guest;
                down += card(&mut part, card_place, item, (*stage, note), chooses, click) + GAP;
            }
            ui.data_mut(|data| data.insert_temp(id, down));
            y += motion::toward(ui.ctx(), id.with("height"), down, motion::FOLD) * share + 8.0;
        }
        y + 12.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake::window;

    fn answer(choices: Value, progress: Value) -> Value {
        let item = |id: &str, advice: &str| {
            json!({ "id": id, "title": format!("Title {id}"), "what": "What", "why": "Why", "advice": advice,
                "size": "small", "commits": ["abcdef1", "https://example.com/pingdotgg/t3code"] })
        };
        let items = [item("one", "worth"), item("two", "maybe"), item("three", "no")];
        let release = json!({ "version": "v0.1.19", "date": "2026-12-27", "url": "https://github.com/pingdotgg/t3code/releases/tag/v0.1.19",
            "verdict": "Two things.", "items": items });
        json!({ "review": { "checkedAt": "2026-12-28T06:00:00Z", "reviewed": "v0.1.19", "releases": [release] },
            "choices": choices, "waiting": [], "progress": progress, "new": true, "refused": null, "busy": false })
    }

    /// Draws a window of this size, and gives all words in it.
    fn words(app: &mut App, size: egui::Vec2, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        fn read(shape: &egui::Shape, all: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| read(shape, all)),
                egui::Shape::Text(text) => {
                    all.push((text.galley.text().to_owned(), text.galley.rect.translate(text.pos.to_vec2())));
                }
                _ => {}
            }
        }
        let ctx = app.ctx.clone();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            theme::install(ui.ctx());
            app.window(ui);
        });
        output.textures_delta.clear();
        let mut all = Vec::new();
        output.shapes.iter().for_each(|shape| read(&shape.shape, &mut all));
        all
    }

    fn click(app: &mut App, size: egui::Vec2, name: &str) {
        let all = words(app, size, Vec::new());
        let pos = all.iter().find(|(words, _)| words == name).unwrap_or_else(|| panic!("no {name}")).1.center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        words(app, size, vec![egui::Event::PointerMoved(pos)]);
        words(app, size, vec![press(true)]);
        words(app, size, vec![press(false)]);
    }

    fn state(app: &App, id: &str) -> Stage {
        app.upstream.known.as_ref().unwrap().stage(id, &HashSet::new()).0
    }

    #[test]
    fn only_addresses_of_t3_code_open() {
        assert_eq!(address_of("abcdef1").as_deref(), Some("https://github.com/pingdotgg/t3code/commit/abcdef1"));
        assert!(address_of("https://github.com/pingdotgg/t3code/pull/7").is_some());
        for wrong in [
            "",
            "main",
            "https://github.com/pingdotgg/t3code-other/pull/7",
            "https://github.com/pingdotgg/t3code/../../else/x",
            "https://github.com/pingdotgg/t3code/%2e%2e/else",
            "https://github.com.example.com/pingdotgg/t3code",
            "https://user@github.com/pingdotgg/t3code",
            "https://github.com:8443/pingdotgg/t3code",
            "http://github.com/pingdotgg/t3code",
            "javascript:alert(1)",
        ] {
            assert_eq!(address_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn what_was_taken_over_is_a_list_of_ids() {
        assert!(TAKEN.iter().all(|id| !id.trim().is_empty()));
        let known = Known {
            choices: vec![Word { id: "one".into(), state: "queued".into(), note: String::new() }],
            progress: vec![Word { id: "one".into(), state: "ready".into(), note: String::new() }],
            ..Known::default()
        };
        assert_eq!(known.stage("one", &HashSet::new()).0, Stage::Ready);
        assert_eq!(known.stage("one", &HashSet::from(["one".into()])).0, Stage::Taken);
    }

    #[test]
    fn a_click_chooses_and_another_takes_it_back() {
        let (mut app, _wire) = window();
        let size = vec2(1000.0, 1000.0);
        app.open_sheet(Sheet::Upstream);
        app.hear_upstream(Ok(answer(json!([]), json!([]))), false);
        words(&mut app, size, Vec::new());
        let all = words(&mut app, size, Vec::new());
        let has = |all: &[(String, Rect)], name: &str| all.iter().any(|(words, _)| words == name);
        assert!(has(&all, "Title one") && has(&all, "Not needed") && !has(&all, "Title three"));
        // One link for each item, because the other address is not one of T3 Code.
        assert_eq!(all.iter().filter(|(words, _)| words == "See the change").count(), 2);
        click(&mut app, size, "Rewrite in Rust");
        assert_eq!(state(&app, "one"), Stage::Queued);
        assert!(has(&words(&mut app, size, Vec::new()), "In the queue"));
        click(&mut app, size, "Take back");
        assert_eq!(state(&app, "one"), Stage::Open);
        click(&mut app, size, "Not for me");
        assert_eq!(state(&app, "one"), Stage::Dismissed);
        let all = words(&mut app, size, Vec::new());
        assert!(!has(&all, "Title one") && has(&all, "Not for me"));
        // Another window shows it, and does not choose.
        app.is_guest = true;
        assert!(!has(&words(&mut app, size, Vec::new()), "Rewrite in Rust"));
        app.choose_upstream("one", None);
        assert_eq!(state(&app, "one"), Stage::Dismissed);
    }

    #[test]
    fn an_old_answer_does_not_undo_a_click() {
        let (mut app, _wire) = window();
        app.hear_upstream(Ok(answer(json!([]), json!([]))), false);
        assert!(app.has_upstream_news());
        app.choose_upstream("one", Some("queued"));
        app.upstream.choosing = 1;
        app.hear_upstream(Ok(answer(json!([]), json!([]))), false);
        assert_eq!(state(&app, "one"), Stage::Queued);
        app.hear_upstream(Ok(answer(json!([]), json!([{ "id": "one", "state": "working" }]))), true);
        assert_eq!(state(&app, "one"), Stage::Working);
        // A server that fails says so, and what was known stays.
        app.hear_upstream(Err("No.".into()), false);
        assert_eq!(state(&app, "one"), Stage::Working);
    }

    #[test]
    fn every_word_and_button_fits_a_small_window() {
        let progress =
            json!([{ "id": "two", "state": "failed", "note": "It needs something that is not there. ".repeat(6) }]);
        for size in [vec2(480.0, 1600.0), vec2(640.0, 1600.0), vec2(1440.0, 1600.0)] {
            let (mut app, _wire) = window();
            app.open_sheet(Sheet::Upstream);
            let mut answer = answer(json!([{ "id": "one", "state": "queued" }]), progress.clone());
            answer["waiting"] = json!(["one"]);
            answer["sendTrouble"] = "refused".into();
            app.hear_upstream(Ok(answer), false);
            words(&mut app, size, Vec::new());
            let all = words(&mut app, size, Vec::new());
            let sheet = crate::pages::sheet_size(size).x;
            let (left, right) = (size.x / 2.0 - sheet / 2.0, size.x / 2.0 + sheet / 2.0);
            let mine =
                ["Title one", "Take back", "See the change", "Did not work. It", "Your choices are not", "Small job"];
            for name in mine {
                let found = all.iter().find(|(words, _)| words.starts_with(name));
                let rect = found.unwrap_or_else(|| panic!("no {name} at {size}")).1;
                assert!(rect.left() >= left && rect.right() <= right, "{name} at {size}: {rect}");
            }
        }
    }
}
