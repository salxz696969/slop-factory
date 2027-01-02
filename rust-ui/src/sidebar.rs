//! The list of agents, as a mail program shows its mail: those that need the person first, then those at work, then the
//! rest by time. Each agent has a face, the title of its thread, and a line about where it stands.
//! With Your window on, that list is the older one: a card for each project, and a colored tab for each thread.

use crate::actions::{Done, Renaming};
use crate::app::{App, FOOTER, HEADER};
use crate::bar::{icon_button, icon_control, square};
use crate::clock;
use crate::model::{Group, ModelSelection, Status, Thread};
use crate::motion;
use crate::peek::Keyed;
use crate::pets::Mood;
use crate::reader::Hint;
use crate::rows::Place;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;
use std::collections::HashSet;

const ROW: f32 = 56.0;
/// The buttons that answer an agent from its row.
const ANSWER: f32 = 39.0;
const MORE: f32 = 38.0;
/// Where the words of a row begin, right of the dot of what is new.
const WORDS: f32 = 17.0;
/// The search over the rows.
const TOOLS: f32 = 42.0;
/// The same of the short list: a row, where its words begin, the search, and the name of a group.
const SHORT: f32 = 50.0;
const SHORT_WORDS: f32 = 28.0;
const SHORT_TOOLS: f32 = 52.0;
const NAME: f32 = 32.0;
/// So many seconds the mouse stays on a row before its card shows.
const CARD_WAIT: f64 = 0.5;
/// An agent that nobody needed for so long sleeps.
const SLEEPS_AFTER: i64 = 3 * 60 * 60 * 1000;

/// The groups from the top of the list down.
const ORDER: [Group; 3] = [Group::Input, Group::Working, Group::Done];

/// The groups of the old list, from the top down: done, then what waits, then what works, then Archive.
const OLD_ORDER: [Group; 4] = [Group::Done, Group::Input, Group::Working, Group::Archive];
const OLD_HEAD: f32 = 36.0;
const OLD_ROW: f32 = 56.0;
/// The rows of a group that opens or closes move at most this far.
const OLD_TRAVEL: f32 = 40.0;
const OLD_PROJECT_HEAD: f32 = 34.0;
const OLD_GAP: f32 = 10.0;
const OLD_GROUP_GAP: f32 = 6.0;
const OLD_PAD: f32 = 6.0;
const OLD_EMPTY: f32 = 34.0;

/// The letters of the old list stay at 400, 500 and 600. `Type::weight` makes 500 and 600 heavier for the new one.
fn weighed(mut look: crate::theme::Type, weight: f32) -> crate::theme::Type {
    look.weight = weight;
    look
}

fn old_look(group: Group) -> (Icon, Color32) {
    match group {
        Group::Done => (icons::CHECK, theme::success()),
        Group::Input => (icons::MESSAGE_CIRCLE_QUESTION_MARK, theme::warning()),
        Group::Working => (icons::LOADER, theme::info()),
        Group::Archive => (icons::ARCHIVE, theme::gray()),
    }
}

fn old_key(project: &str, group: Group) -> String {
    format!("{project}\0{group:?}")
}

fn old_shut() -> egui::Id {
    egui::Id::unique("old groups shut")
}

fn old_archives() -> egui::Id {
    egui::Id::unique("old archives open")
}

/// Archive starts closed. The other groups start open. Neither is written down.
fn old_group_closed(ctx: &egui::Context, project: &str, group: Group) -> bool {
    let key = old_key(project, group);
    let (id, open) = if group == Group::Archive { (old_archives(), true) } else { (old_shut(), false) };
    let held = ctx.data(|data| data.get_temp::<HashSet<String>>(id).unwrap_or_default());
    if open { !held.contains(&key) } else { held.contains(&key) }
}

fn turn_old_group(ctx: &egui::Context, project: &str, group: Group) {
    let key = old_key(project, group);
    let id = if group == Group::Archive { old_archives() } else { old_shut() };
    ctx.data_mut(|data| {
        let mut held = data.get_temp::<HashSet<String>>(id).unwrap_or_default();
        if !held.remove(&key) {
            held.insert(key);
        }
        data.insert_temp(id, held);
    });
}

/// The fold of one group. It starts where the group already is, so a group that begins open does not play on arrival.
fn old_group_share(ctx: &egui::Context, project: &str, group: Group, closed: bool) -> f32 {
    let goal = f32::from(u8::from(!closed));
    motion::toward(ctx, egui::Id::unique(("old group opens", project, group)), goal, motion::FOLD)
}

fn old_waiting(painter: &egui::Painter, right: f32, y: f32, waiting: usize) -> f32 {
    let count = weighed(sm(theme::warning_text()).size(10.0, 10.0), 500.0).lay(painter, &waiting.to_string(), 40.0);
    let wide = (count.size().x + 8.0).max(16.0);
    let badge = Rect::from_min_size(pos2(right - wide, y - 8.0), vec2(wide, 16.0));
    theme::fill(painter, badge, 4.0, tint(theme::warning(), 0.16));
    painter.galley(badge.center() - count.size() / 2.0, count, theme::warning_text());
    badge.left() - 6.0
}

fn old_card_ink(accent: Option<Color32>, active: bool) -> (Color32, Color32) {
    match (accent, active) {
        (Some(color), true) => (tint(color, 0.10), tint(color, 0.45)),
        (Some(color), false) => (tint(color, 0.045), tint(color, 0.18)),
        (None, true) => (tint(theme::text(), 0.045), tint(theme::text(), 0.22)),
        (None, false) => (tint(theme::text(), 0.025), tint(theme::text(), 0.10)),
    }
}

/// One status group inside an old project card.
struct OldBand {
    group: Group,
    threads: Vec<Thread>,
    /// Every thread while the group is opening, and only the ones that stay once it is shut.
    shown: Vec<Thread>,
    closed: bool,
    /// The open thread among `shown`. Its row stays while the others fold under it.
    selected: Option<usize>,
    /// Shut, with Ctrl+Tab on a row here, so that row and the open thread both stay.
    stacked: bool,
    /// How tall the rows above and below the open thread are. A long group folds by at most one list.
    above: f32,
    below: f32,
    /// 0 while shut, 1 while open, and the fold between those.
    share: f32,
}

impl OldBand {
    /// Where the open thread begins, below the head.
    fn kept_y(&self) -> f32 {
        self.above * self.share
    }

    /// Where the rows below the open thread begin.
    fn after(&self) -> f32 {
        if self.stacked {
            return self.shown.len() as f32 * OLD_ROW;
        }
        self.kept_y() + if self.selected.is_some() { OLD_ROW } else { 0.0 }
    }

    fn height(&self) -> f32 {
        let body = self.after() + self.below * self.share;
        if body == 0.0 { OLD_HEAD } else { OLD_HEAD + body + 4.0 }
    }

    /// Where a row stands below the head, and the part of the panel that shows it.
    /// While the group opens, the rows come out from under what is above them.
    fn place(&self, number: usize) -> (f32, f32, f32) {
        let natural = number as f32 * OLD_ROW;
        if self.stacked {
            return (natural, 0.0, self.after());
        }
        let behind = |span: f32| (1.0 - self.share) * span.min(OLD_TRAVEL);
        match self.selected {
            Some(kept) if number == kept => (self.kept_y(), self.kept_y(), self.after()),
            Some(kept) if number < kept => (natural - behind(self.above), 0.0, self.kept_y()),
            _ => {
                let first = self.selected.map_or(0.0, |kept| (kept + 1) as f32 * OLD_ROW);
                let end = self.after() + self.below * self.share;
                (self.after() + natural - first - behind(self.below), self.after(), end)
            }
        }
    }
}

/// One project card in the old list.
struct OldCard {
    project: String,
    active: bool,
    closed: bool,
    empty: bool,
    height: f32,
    bands: Vec<OldBand>,
    /// Threads that stay on the card while the project itself is closed.
    kept: Vec<Thread>,
}

/// What stands in the list, from the top down.
enum Line {
    Project {
        id: String,
        count: usize,
        closed: bool,
        /// It is closed, and the open chat or somebody who waits is in it.
        holds: bool,
        waits: bool,
    },
    Group(Group, String),
    Agent(Group, Box<Thread>),
    /// So many chats from outside are left out here.
    More(String, usize),
    Archive,
}

impl App {
    /// The projects of the open tabs, with Home first.
    pub fn sidebar_projects(&self) -> Vec<String> {
        let mut open: Vec<String> = self.laptop.iter().filter(|it| !it.is_empty()).cloned().collect();
        for tab in &self.stored.tabs {
            if !open.contains(&tab.project) {
                open.push(tab.project.clone());
            }
        }
        open
    }

    /// The projects whose agents the list shows: all that are open, or the one in front with those beside it.
    pub fn list_projects(&self) -> Vec<String> {
        match self.project_id().filter(|_| self.stored.one_project) {
            // In the order of the strip, so that nothing jumps when another one gets the keyboard.
            Some(_) => {
                let (mut shown, order) = (self.projects_together(), self.sidebar_projects());
                shown.sort_by_key(|id| order.iter().position(|it| it == id));
                shown
            }
            None => self.sidebar_projects(),
        }
    }

    /// The threads of a group in the order of the list.
    pub fn listed(&self, group: Group) -> Vec<&Thread> {
        self.shell.listed(&self.list_projects(), group)
    }

    /// How many agents of the open projects wait for the person.
    pub fn waiting_threads(&self) -> usize {
        self.shell.listed(&self.sidebar_projects(), Group::Input).len()
    }

    /// The groups that the list shows now, from the top down.
    pub fn shown_groups(&self) -> impl Iterator<Item = Group> {
        ORDER.into_iter()
    }

    fn is_usable(&self, choice: &ModelSelection) -> bool {
        self.config.provider(&choice.instance_id).is_some_and(|provider| provider["enabled"] == true)
    }

    /// The account and model that the settings of the project or of all want for new threads.
    pub fn set_model(&self) -> Option<ModelSelection> {
        let project = self.project_id().and_then(|id| self.shell.project(&id)?.default_model_selection.clone());
        let usual = || serde_json::from_value(self.config.settings["defaultModelSelection"].clone()).ok();
        project.or_else(usual).filter(|choice| self.is_usable(choice))
    }

    /// The account and model a new thread starts with, when no other thread was open before. Chats do not move to
    /// another account by themselves, so it is the wanted one also when that account is nearly used.
    pub fn new_model(&self) -> ModelSelection {
        self.wanted_model()
    }

    fn wanted_model(&self) -> ModelSelection {
        let own = || self.shell.threads.values().filter(|thread| thread.outside.is_none());
        let latest = || own().max_by_key(|thread| thread.created_at);
        let latest = || {
            latest()
                .map(|thread| crate::context::without_own_size(&thread.model_selection))
                .filter(|choice| self.is_usable(choice))
        };
        // Slot 1 of Favorites comes first.
        let first =
            || self.slots().into_iter().find(|choice| self.is_usable(choice) && self.model_entry(choice).is_some());
        first().or_else(|| self.set_model()).or_else(latest).unwrap_or_else(|| {
            let enabled = || self.config.providers.iter().filter(|provider| provider["enabled"] == true);
            // One that is not on this computer has no models, and one that nobody signed in to answers nothing.
            let ready = |provider: &&serde_json::Value| {
                provider["auth"]["status"] != "unauthenticated" && !matches!(provider["status"].as_str(), Some("error"))
            };
            let there = || enabled().filter(|provider| provider["installed"] != false);
            let first = there().find(ready).or_else(|| there().next()).or_else(|| enabled().next());
            let models = first.and_then(|provider| provider["models"].as_array());
            let model =
                models.and_then(|models| models.iter().find(|model| model["isDefault"] == true).or(models.first()));
            let text = |value: Option<&str>| value.unwrap_or_default().to_owned();
            ModelSelection {
                instance_id: text(first.and_then(|provider| provider["instanceId"].as_str())),
                model: text(model.and_then(|model| model["slug"].as_str())),
                options: None,
            }
        })
    }

    pub fn mood_of(&self, thread: &Thread) -> Mood {
        if thread.is_archived() {
            return Mood::Asleep;
        }
        let idle = self.now - thread.active_at() > SLEEPS_AFTER;
        match thread.status() {
            Status::Preparing | Status::Working | Status::Waiting | Status::Checking => Mood::Busy,
            Status::Failed | Status::Limited | Status::Stopped => Mood::Worried,
            Status::Ready if thread.is_unread() => Mood::Proud,
            Status::Ready if idle && self.open.as_deref() != Some(thread.id.as_str()) => Mood::Asleep,
            Status::Ready if !idle => Mood::Proud,
            Status::Ready => Mood::Awake,
            _ => Mood::Asks,
        }
    }

    /// How the pet below the list feels: what needs the person goes before what is done.
    fn mood_of_all(&self) -> Mood {
        let moods: Vec<Mood> = self
            .shell
            .threads
            .values()
            .filter(|it| !it.is_archived() && it.outside.is_none())
            .map(|it| self.mood_of(it))
            .collect();
        let first = [Mood::Asks, Mood::Busy, Mood::Worried, Mood::Proud, Mood::Awake];
        first.into_iter().find(|mood| moods.contains(mood)).unwrap_or(Mood::Awake)
    }

    pub fn is_studio(&self) -> bool {
        self.stored.look.layout == crate::look::Layout::Studio
    }

    pub fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        crate::scene::panel(ui.painter(), area);
        if crate::look::current().old_chrome {
            self.shades().paint_old_band(ui.painter(), area);
        }
        crate::glass::seam(ui.painter(), area.right() - 1.0, area.top(), area.bottom());
        let projects = self.list_projects();
        let (top, foot) = if self.is_studio() {
            (self.short_head(ui, area, &projects), self.short_foot(ui, area))
        } else {
            (self.list_head(ui, area, &projects), self.list_foot(ui, area))
        };
        let look = &self.stored.look;
        let foot = if look.pets && look.pet_place == crate::look::PetPlace::Sidebar && foot - top > 200.0 {
            let floor = Rect::from_min_max(pos2(area.left() + 8.0, foot - 4.0), pos2(area.right() - 8.0, foot));
            crate::pets::on_floor(ui, floor, &look.pet, &look.hat, self.mood_of_all(), 0);
            foot - crate::pets::SIDE - 4.0
        } else {
            foot
        };
        let list = Rect::from_min_max(pos2(area.left(), top), pos2(area.right() - 1.0, foot));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("threads").auto_shrink(false).show(&mut inside, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !self.search_list(ui, &projects) {
                if crate::look::current().old_chrome {
                    self.old_cards(ui, list);
                } else {
                    self.agents(ui, list);
                    self.outside_list(ui, list.width());
                }
            }
            ui.add_space(8.0);
        });
    }

    fn new_thread_button(&mut self, ui: &mut Ui, place: Rect) {
        let button = icon_control(ui, place, "New thread", icons::SQUARE_PEN, 17.0, theme::icon());
        if button.keys(self, "New thread", "chat.new").clicked() && self.run_command(ui, "chat.new") {
            self.log_command("chat.new", None);
        }
    }

    /// The search and the pencil of the short list. Gives where the list begins.
    fn short_head(&mut self, ui: &mut Ui, area: Rect, projects: &[String]) -> f32 {
        if crate::look::current().old_chrome {
            self.search_field(ui, area, projects);
            let row = Rect::from_min_size(
                pos2(area.left() + 8.0, area.top() + SHORT_TOOLS + 6.0),
                vec2(area.width() - 16.0, 28.0),
            );
            self.old_new_thread(ui, row);
            return area.top() + SHORT_TOOLS + 34.0;
        }
        self.search_field(ui, area.with_max_x(area.right() - 32.0), projects);
        self.new_thread_button(ui, square(area.right() - 40.0, area.top() + 12.0, 28.0));
        area.top() + SHORT_TOOLS
    }

    /// "New thread" as a row of words, under the search.
    fn old_new_thread(&mut self, ui: &Ui, rect: Rect) {
        let response = ui.interact(rect, ui.scope_id().with("old new thread"), Sense::click());
        if response.hovered() {
            theme::fill(ui.painter(), rect, 6.0, theme::hover());
        }
        let ink = if response.hovered() { theme::text() } else { theme::icon() };
        icons::SQUARE_PEN.draw(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), 16.0, ink);
        let words = if response.hovered() { theme::text() } else { tint(theme::text(), 0.85) };
        weighed(sm(words), 500.0).at(ui.painter(), pos2(rect.left() + 36.0, rect.center().y - 8.0), "New thread");
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.keys(self, "New thread", "chat.new").clicked() && self.run_command(ui, "chat.new") {
            self.log_command("chat.new", None);
        }
    }

    /// Gives where the list begins.
    fn list_head(&mut self, ui: &mut Ui, area: Rect, projects: &[String]) -> f32 {
        let band = area.top() + HEADER;
        self.drags_window(ui, area.with_max_y(band));
        let name = match projects {
            [project] if self.stored.one_project => self.project_name(project),
            _ => "Agents".to_owned(),
        };
        let pencil = square(area.right() - 42.0, area.top() + 13.0, 28.0);
        let title = crate::theme::title(theme::text()).size(22.0, 28.0);
        title.within(ui.painter(), area.min + vec2(18.0, 13.0), &name, pencil.left() - area.left() - 30.0);
        self.new_thread_button(ui, pencil);
        self.search_field(ui, area.with_min_y(band - 10.0), projects);
        band + TOOLS
    }

    /// What the computer does, and what can be done for the whole program. Gives where it begins: without anything to
    /// say it takes no room.
    fn list_foot(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let stats = !self.stored.look.stats.is_empty();
        if !(stats || self.undo.has_any(self.now) || self.is_pressed() || self.update.has_offer()) {
            return area.bottom();
        }
        let left = area.left() + 6.0;
        let foot = area.with_min_y(area.bottom() - self.foot_height(ui, area, left));
        self.foot_tools(ui, foot, left);
        foot.top()
    }

    /// How much of the plans is used, and the ways to the settings, below the short list. Gives where it begins.
    fn short_foot(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let mut left = area.left() + 9.0;
        let foot = area.with_min_y(area.bottom() - self.foot_height(ui, area, left + 62.0));
        for (name, icon, command) in
            [("Settings", icons::SETTINGS, "settings.open"), ("Activity", icons::ACTIVITY, "activity.open")]
        {
            let place = square(left, foot.bottom() - FOOTER + 3.0, 28.0);
            if icon_control(ui, place, name, icon, 16.0, theme::icon()).keys(self, name, command).clicked()
                && self.run_command(ui, command)
            {
                self.log_command(command, None);
            }
            left += 31.0;
        }
        self.foot_tools(ui, foot, left);
        if crate::look::current().old_chrome {
            return foot.top();
        }
        let bars =
            Rect::from_min_max(pos2(area.left() + 16.0, foot.top() - 38.0), pos2(area.right() - 16.0, foot.top()));
        if self.limit_bars(ui, bars) { bars.top() - 6.0 } else { foot.top() }
    }

    /// Where the stats begin, and how much room they have on the lines over the last one and on the last one, whose
    /// buttons end at `left`. When there are such lines, those buttons have the last one for themselves.
    fn stats_room(&self, painter: &egui::Painter, area: Rect, left: f32) -> (f32, [f32; 2]) {
        let whole = area.right() - 9.0;
        let end = whole - 32.0 - if self.is_pressed() { 32.0 } else { 0.0 };
        let (first, room) = (area.left() + 6.0, [whole - left, end - left]);
        if left <= first || self.meter_lines(painter, room) == 1 { (left, room) } else { (first, [whole - first, 0.0]) }
    }

    fn foot_height(&self, ui: &Ui, area: Rect, left: f32) -> f32 {
        if crate::look::current().old_chrome {
            return FOOTER;
        }
        let (_, room) = self.stats_room(ui.painter(), area, left);
        FOOTER + (self.meter_lines(ui.painter(), room).max(1) - 1) as f32 * crate::meters::LINE
    }

    /// The right end of the last line, and from `left` on what the person wants to see there.
    fn foot_tools(&mut self, ui: &mut Ui, area: Rect, left: f32) {
        let line = area.bottom() - FOOTER;
        let top = line + 5.5;
        let stats = !self.stored.look.stats.is_empty();
        let mut end = area.right() - 9.0;
        if stats || self.update.has_offer() {
            self.update_button(ui, end - 28.0, top);
            end -= 32.0;
        }
        if self.pressure_warning(ui, end, top) {
            end -= 32.0;
        }
        let undo = Rect::from_min_max(pos2((end - 112.0).max(left), top), pos2(end, top + 28.0));
        self.undo_button(ui, undo);
        if self.undo.has_any(self.now) {
            end = undo.left() - 4.0;
        }
        if stats && !crate::look::current().old_chrome {
            let (left, room) = self.stats_room(ui.painter(), area, left);
            self.meters(ui, pos2(left, line + 11.5), room, end);
        }
    }

    /// Takes back for some seconds what went to Archive or was discarded.
    fn undo_button(&mut self, ui: &Ui, place: Rect) {
        let done = self.undo.list(self.now);
        let (count, word) = (done.len(), done.first().map(Done::word));
        let share = motion::shows(ui.ctx(), ui.scope_id().with("undo shows"), word.is_some(), motion::NOTE);
        let last = egui::Id::unique("undo words").with(ui.ctx().viewport_id());
        if word.is_some() {
            let words = if count == 1 { "Undo".to_owned() } else { format!("Undo {count}") };
            ui.data_mut(|data| data.insert_temp(last, words));
            // It goes away without a movement of the mouse.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else if share <= 0.0 {
            return;
        }
        // The last words stay until they have faded, without a click in them.
        let words = ui.data(|data| data.get_temp::<String>(last)).unwrap_or_default();
        let words = xs(tint(theme::text(), share)).weight(500.0).lay(ui.painter(), &words, place.width() - 38.0);
        let keys = self.shortcuts.label("thread.undo");
        let keys = xs(tint(theme::muted(), share)).size(11.0, 16.0).lay(ui.painter(), &keys, 80.0);
        let bare = 28.0 + words.size().x + 10.0;
        let full = bare + 8.0 + keys.size().x;
        let has_keys = keys.size().x > 0.0 && full <= place.width();
        let rect = Rect::from_min_size(place.min, vec2(if has_keys { full } else { bare }, place.height()));

        let since = motion::mark(ui);
        let sense = if word.is_some() { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, ui.scope_id().with("undo"), sense);
        let near = motion::lit(ui, &response, response.hovered());
        theme::fill(ui.painter(), rect, 8.0, tint(theme::text(), (0.07 + 0.05 * near) * share));
        icons::UNDO_2.draw(ui.painter(), pos2(rect.left() + 15.0, rect.center().y), 14.0, tint(theme::icon(), share));
        let top = rect.center().y - 8.0;
        let after = rect.left() + 28.0 + words.size().x + 8.0;
        ui.painter().galley(pos2(rect.left() + 28.0, top), words, theme::text());
        if has_keys {
            ui.painter().galley(pos2(after, top), keys, theme::muted());
        }
        motion::press(ui, &response, since);
        if let Some(word) = word {
            crate::keyboard::ring(ui.painter(), &response, 8.0);
            let (enabled, name) = (ui.is_enabled(), format!("Undo: {count} {word}"));
            response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.undo_last();
            }
        }
    }

    /// The agents of a project as they stand in the list, with the chats from outside among them, and how many of
    /// those are left out.
    fn rows_in(&self, project: &str) -> (Vec<(Group, Thread)>, usize) {
        let (outside, rest) = self.outside_of(project);
        let mut out = Vec::new();
        for group in self.shown_groups() {
            let mut threads = self.shell.listed(&[project], group);
            threads.extend(outside.iter().filter(|thread| thread.group() == group));
            if group == Group::Done {
                threads.sort_by_key(|thread| (thread.pinned_at.is_none(), -thread.finished_at(), thread.id.clone()));
            }
            out.extend(threads.into_iter().map(|thread| (group, thread.clone())));
        }
        (out, rest)
    }

    fn lines(&self, archive: &[Thread]) -> Vec<Line> {
        let (grouped, studio) = (self.is_grouped(), self.is_studio());
        let mut lines = Vec::new();
        for project in self.list_projects() {
            let (rows, rest) = self.rows_in(&project);
            let closed = grouped && self.stored.projects_closed.contains(&project);
            if grouped && (rows.len() + rest > 0 || self.is_together(&project)) {
                let holds = |(_, thread): &(Group, Thread)| self.is_thread_in_main(&thread.id);
                lines.push(Line::Project {
                    count: rows.len() + rest,
                    closed,
                    holds: closed && rows.iter().any(holds),
                    waits: closed && rows.iter().any(|(group, _)| *group == Group::Input),
                    id: project.clone(),
                });
            }
            if closed {
                continue;
            }
            let mut last = None;
            for (group, thread) in rows {
                if studio && !grouped && last != Some(group) {
                    lines.push(Line::Group(group, project.clone()));
                    last = Some(group);
                }
                lines.push(Line::Agent(group, Box::new(thread)));
            }
            if rest > 0 {
                lines.push(Line::More(project, rest));
            }
        }
        if !archive.is_empty() {
            lines.push(Line::Archive);
            if self.archive_open {
                lines.extend(archive.iter().map(|thread| Line::Agent(Group::Archive, Box::new(thread.clone()))));
            }
        }
        lines
    }

    fn agents(&mut self, ui: &mut Ui, list: Rect) {
        let archive: Vec<Thread> = self.listed(Group::Archive).into_iter().cloned().collect();
        let lines = self.lines(&archive);
        let has_agents = lines.iter().any(|line| !matches!(line, Line::Archive | Line::Agent(Group::Archive, _)));
        let is_empty = self.shell.loaded && !has_agents && !self.has_folders();
        if lines.is_empty() {
            if is_empty {
                self.no_agents(ui, list);
            }
            return;
        }

        let studio = self.is_studio();
        let usual = self.row_height();
        let mut places = Vec::new();
        let mut top = if studio { 0.0 } else { 4.0 };
        let mut tops = Vec::with_capacity(lines.len());
        for line in &lines {
            let height = match line {
                Line::Project { .. } => crate::outside::HEAD,
                Line::Group(..) => NAME,
                Line::More(..) => crate::outside::LINE,
                Line::Archive => MORE,
                Line::Agent(group, thread) => {
                    let height = usual + if self.can_answer(thread) { ANSWER } else { 0.0 };
                    places.push(Place { key: thread.id.clone(), top, height, group: *group });
                    height
                }
            };
            tops.push((top, height));
            top += height;
        }
        let (canvas, _) = ui.allocate_exact_size(vec2(list.width(), top), Sense::hover());
        if is_empty {
            let room = list.with_min_y(canvas.top() + MORE + 8.0);
            if room.height() > 120.0 {
                self.no_agents(ui, room);
            }
        }

        let time = ui.input(|input| input.time);
        let closed = &self.stored.projects_closed;
        let shelves = format!("{:?} {closed:?} {} {studio}", self.list_projects(), self.archive_open);
        self.rows.update(places, shelves, motion::still(ui.ctx()), time);
        self.rows.draw_leaving(ui.painter(), time);
        let (left, wide) = (canvas.left() + 8.0, canvas.width() - 15.0);
        for (line, (top, height)) in lines.iter().zip(tops) {
            let at = pos2(left, canvas.top() + top);
            match line {
                Line::Project { .. } => {
                    let place = Rect::from_min_size(at + vec2(0.0, 6.0), vec2(wide, height - 8.0));
                    if ui.is_rect_visible(place) {
                        self.project_line(ui, place, line);
                    }
                }
                Line::Group(group, project) => {
                    let at = at + vec2(8.0, 10.0);
                    let look = xs(theme::muted()).size(12.0, 16.0);
                    let wide = look.weight(600.0).label(ui, at, group.name()).rect.width();
                    let same = |line: &&Line| matches!(line, Line::Agent(of, _) if of == group);
                    let count = lines.iter().filter(same).count();
                    look.at(ui.painter(), at + vec2(wide + 6.0, 0.0), &count.to_string());
                    if *group == Group::Done {
                        let line = Rect::from_min_size(pos2(left, canvas.top() + top), vec2(wide, height));
                        if ui.rect_contains_pointer(line) {
                            let place = square(line.right() - 28.0, line.center().y - 12.0, 24.0);
                            self.archive_mark(ui, place, project);
                        }
                    }
                }
                Line::More(project, rest) => {
                    let place = Rect::from_min_size(at + vec2(0.0, 1.0), vec2(wide, height - 4.0));
                    self.more_line(ui, place, project, *rest);
                }
                Line::Archive => {
                    let line = Rect::from_min_size(at + vec2(0.0, 5.0), vec2(wide, 28.0));
                    let holds = archive.iter().any(|thread| self.is_thread_in_main(&thread.id));
                    self.archive_line(ui, line, archive.len(), holds);
                }
                Line::Agent(_, thread) => {
                    let (away, share) = self.rows.now(&thread.id, time);
                    let row = Rect::from_min_size(at + vec2(0.0, away + 1.0), vec2(wide, height - 2.0));
                    if self.switcher.as_mut().is_some_and(|list| list.goes_to(&thread.id)) {
                        ui.scroll_to_rect(row.translate(vec2(0.0, -away)).expand(8.0), None);
                    }
                    if ui.is_rect_visible(row) {
                        self.status.drawn.thread_rows = true;
                        let (since, before) = (motion::mark(ui), ui.opacity());
                        ui.multiply_opacity(share);
                        self.row(ui, row, thread, self.is_thread_in_main(&thread.id));
                        ui.set_opacity(before);
                        self.rows.keep(thread.id.clone(), motion::painted(ui, since));
                    }
                }
            }
        }
        if self.rows.moving(time) {
            ui.ctx().request_repaint();
        }
    }

    /// The name of a project over its agents. A click closes and opens it.
    fn project_line(&mut self, ui: &mut Ui, rect: Rect, line: &Line) {
        let Line::Project { id, count, closed, holds, waits } = line else { return };
        let response = ui.interact(rect, ui.scope_id().with(("project of the list", id)), Sense::click());
        let near = ui.rect_contains_pointer(rect);
        let painter = ui.painter().clone();
        if near {
            theme::fill(&painter, rect, 8.0, theme::hover());
        }
        crate::keyboard::ring(&painter, &response, 8.0);
        let middle = rect.center().y;
        self.project_icon(ui, Rect::from_center_size(pos2(rect.left() + 16.0, middle), vec2(16.0, 16.0)), id);
        let mut end = rect.right() - 28.0;
        let mut on_button = false;
        if near {
            if self.is_together(id) {
                let place = square(end - 24.0, middle - 12.0, 24.0);
                let button = icon_control(ui, place, "Take out of the split", icons::X, 13.0, theme::muted());
                let button = button.hint("Take out of the split");
                on_button |= button.hovered();
                if button.clicked() {
                    self.put_project_away(id);
                }
                end = place.left();
            }
            let place = square(end - 24.0, middle - 12.0, 24.0);
            let button = icon_control(ui, place, "New agent here", icons::SQUARE_PEN, 13.0, theme::muted());
            let button = button.hint("New agent here");
            on_button |= button.hovered();
            if button.clicked() {
                self.new_agent_in(id);
            }
            end = place.left();
        }
        let name = self.project_name(id);
        let color = if *holds || !closed { theme::text() } else { theme::muted() };
        let words = sm(color).size(13.0, 18.0).weight(650.0);
        let top = middle - 9.0;
        let left = rect.left() + 32.0;
        let wide = words.within(&painter, pos2(left, top), &name, end - left - 28.0);
        let color = if *waits { theme::meter_warning() } else { theme::muted() };
        xs(color).at(&painter, pos2(left + 8.0 + wide, top + 1.0), &count.to_string());
        let goal = f32::from(u8::from(!closed));
        let share = motion::toward(ui.ctx(), response.id.with("opens"), goal, motion::FOLD);
        motion::chevron(&painter, pos2(rect.right() - 16.0, middle), 14.0, theme::muted(), share);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, !closed, &name));
        let tab = self.stored.tabs.iter().find(|tab| &tab.project == id).map(|tab| tab.id.clone());
        if let Some(tab) = tab {
            let menu = egui::Popup::context_menu(&response).frame(crate::title_menu::frame());
            menu.show(|ui| self.tab_menu(ui, &tab));
        }
        let pressed = response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on_button;
        if pressed && !self.stored.projects_closed.remove(id) {
            self.stored.projects_closed.insert(id.clone());
        }
    }

    pub fn row_height(&self) -> f32 {
        if self.is_studio() { SHORT } else { ROW }
    }

    fn archive_line(&mut self, ui: &Ui, line: Rect, count: usize, holds: bool) {
        let response = ui.interact(line, ui.scope_id().with("archive"), Sense::click());
        let painter = ui.painter();
        if response.hovered() {
            theme::fill(painter, line, 8.0, theme::hover());
        }
        crate::keyboard::ring(painter, &response, 8.0);
        let (sign, left) = if self.is_studio() { (15.0, SHORT_WORDS) } else { (24.5, 39.0) };
        // The closed archive tells that the open chat is in it.
        let color = if holds && !self.archive_open { theme::text() } else { theme::muted() };
        icons::ARCHIVE.draw(painter, pos2(line.left() + sign, line.center().y), 15.0, color);
        let words = sm(color).weight(500.0);
        let end = words.at(painter, line.min + vec2(left, 4.0), "Archive");
        xs(theme::muted()).at(painter, line.min + vec2(left + end + 8.0, 6.0), &count.to_string());
        let goal = f32::from(u8::from(self.archive_open));
        let share = motion::toward(ui.ctx(), ui.scope_id().with("archive opens"), goal, motion::FOLD);
        motion::chevron(painter, pos2(line.right() - 16.0, line.center().y), 14.0, theme::muted(), share);
        let (enabled, open) = (ui.is_enabled(), self.archive_open);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, open, "Archive"));
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.archive_open ^= true;
        }
    }

    fn no_agents(&mut self, ui: &Ui, room: Rect) {
        if crate::look::current().old_chrome {
            self.old_home_card(ui, room);
            return;
        }
        let room = room.with_max_y(room.top() + room.height().min(320.0));
        crate::mascot::state(ui, room, crate::mascot::Scene::Sleep, "No agents yet", "Write a message to start one.");
    }

    /// The Home card from before the short list: a border, the laptop, the name, and the empty line inside it.
    fn old_home_card(&mut self, ui: &Ui, room: Rect) {
        let id = self.project_id().filter(|id| !id.is_empty()).or_else(|| self.laptop.clone());
        let name = id
            .as_ref()
            .map(|id| self.project_name(id))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| crate::bar::HOME.into());
        let wide = (room.width() - 10.0).max(40.0);
        let card = Rect::from_min_size(pos2(room.left() + 5.0, room.top() + 2.0), vec2(wide, 68.0));
        let painter = ui.painter();
        theme::fill(painter, card, 12.0, tint(theme::text(), 0.045));
        theme::outline(painter, card, 12.0, tint(theme::text(), 0.22));
        let head = card.with_max_y(card.top() + 34.0);
        let head_hit = ui.interact(head, ui.scope_id().with("home card"), Sense::click());
        if head_hit.hovered() {
            let pill = Rect::from_min_size(head.min + vec2(4.0, 4.0), vec2(head.width() - 8.0, 26.0));
            theme::fill(painter, pill, 8.0, theme::hover());
        }
        motion::chevron(painter, pos2(head.right() - 16.0, head.center().y), 14.0, theme::muted(), 1.0);
        let icon = square(head.left() + 10.0, head.center().y - 8.0, 16.0);
        if let Some(id) = &id {
            self.project_icon(ui, icon, id);
        } else {
            icons::LAPTOP.draw(painter, icon.center(), 16.0, theme::muted());
        }
        let title = sm(theme::text()).weight(600.0);
        title.within(painter, pos2(head.left() + 32.0, head.top() + 8.0), &name, head.width() - 70.0);
        let place = Rect::from_min_size(pos2(card.left() + 5.0, head.bottom()), vec2(card.width() - 10.0, 34.0));
        let response = ui.interact(place, ui.scope_id().with("empty threads"), Sense::click());
        let color = if response.hovered() { theme::muted() } else { tint(theme::muted(), 0.6) };
        let words = format!("No threads in {name} yet");
        let galley = xs(color).lay(painter, &words, 220.0);
        painter.galley(place.center() - galley.size() / 2.0, galley, color);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && self.run_command(ui, "chat.new") {
            self.log_command("chat.new", None);
        }
    }

    /// Project cards, each with its colored groups and thread tabs.
    fn old_cards(&mut self, ui: &mut Ui, list: Rect) {
        let projects = self.list_projects();
        if projects.is_empty() {
            self.old_home_card(ui, list);
            return;
        }
        let cards: Vec<OldCard> = projects.iter().map(|project| self.old_card(ui, project)).collect();
        let total: f32 = cards.iter().map(|card| card.height + OLD_GAP).sum();
        let (canvas, _) = ui.allocate_exact_size(vec2(list.width(), total.max(1.0)), Sense::hover());
        let wide = (canvas.width() - 10.0).max(40.0);
        let mut top = canvas.top();
        for card in cards {
            let place = Rect::from_min_size(pos2(canvas.left() + 5.0, top), vec2(wide, card.height));
            top += card.height + OLD_GAP;
            if ui.is_rect_visible(place.expand(40.0)) || self.switcher.is_some() {
                self.draw_old_card(ui, place, card);
            }
        }
    }

    fn old_card(&self, ui: &Ui, project: &str) -> OldCard {
        let active = self.project_id().as_deref() == Some(project);
        let (outside, _) = self.outside_of(project);
        let open = self.open.clone();
        let bands = OLD_ORDER
            .into_iter()
            .filter_map(|group| self.band_of(ui, project, group, active, &outside, open.as_deref()))
            .collect::<Vec<_>>();
        let empty = bands.iter().all(|band| band.threads.is_empty());
        let closed = self.stored.projects_closed.contains(project);
        let kept = if closed {
            bands
                .iter()
                .flat_map(|band| &band.threads)
                .filter(|thread| self.stays(thread, open.as_deref()))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let height = self.old_card_height(closed, empty, &bands, kept.len());
        OldCard { project: project.to_owned(), active, closed, empty, height, bands, kept }
    }

    fn stays(&self, thread: &Thread, open: Option<&str>) -> bool {
        open == Some(thread.id.as_str()) || self.is_marked(&thread.id)
    }

    fn old_card_height(&self, closed: bool, empty: bool, bands: &[OldBand], kept: usize) -> f32 {
        if closed {
            return OLD_PROJECT_HEAD + kept as f32 * OLD_ROW;
        }
        if empty {
            return OLD_PROJECT_HEAD + if self.shell.loaded { OLD_EMPTY } else { 0.0 };
        }
        let bodies: f32 = bands.iter().map(OldBand::height).sum();
        let gaps = bands.len().saturating_sub(1) as f32 * OLD_GROUP_GAP;
        OLD_PROJECT_HEAD + bodies + gaps + OLD_PAD
    }

    fn band_of(
        &self,
        ui: &Ui,
        project: &str,
        group: Group,
        active: bool,
        outside: &[Thread],
        open: Option<&str>,
    ) -> Option<OldBand> {
        let mut threads: Vec<Thread> = self.shell.listed(&[project], group).into_iter().cloned().collect();
        for thread in outside.iter().filter(|thread| thread.group() == group) {
            if threads.iter().all(|known| known.id != thread.id) {
                threads.push(thread.clone());
            }
        }
        if group == Group::Done {
            threads.sort_by_key(|thread| (thread.pinned_at.is_none(), -thread.finished_at(), thread.id.clone()));
        }
        if !active && threads.is_empty() {
            return None;
        }
        let closed = old_group_closed(ui.ctx(), project, group);
        let share = old_group_share(ui.ctx(), project, group, closed);
        // Shut shows only the open thread. While it moves, every row is there and the clip does the hiding.
        let folded = share == 0.0;
        let shown: Vec<Thread> = threads.iter().filter(|thread| self.stays(thread, open) || !folded).cloned().collect();
        let selected = shown
            .iter()
            .position(|thread| open == Some(thread.id.as_str()))
            .or_else(|| shown.iter().position(|thread| self.is_marked(&thread.id)));
        let stacked = folded && shown.iter().any(|thread| self.is_marked(&thread.id));
        let most = if share < 1.0 { ui.clip_rect().height() } else { f32::INFINITY };
        let above = (selected.unwrap_or(0) as f32 * OLD_ROW).min(most);
        let below = ((shown.len() - selected.map_or(0, |kept| kept + 1)) as f32 * OLD_ROW).min(most);
        Some(OldBand { group, threads, shown, closed, selected, stacked, above, below, share })
    }

    fn old_accent(&self, project: &str) -> Option<Color32> {
        if self.is_laptop(project) {
            None
        } else {
            self.shell.project(project).map(|project| self.project_color(project))
        }
    }

    fn draw_old_card(&mut self, ui: &mut Ui, card: Rect, block: OldCard) {
        let painter = ui.painter().clone();
        let accent = self.old_accent(&block.project);
        let (fill, line) = old_card_ink(accent, block.active);
        theme::fill(&painter, card, 12.0, fill);
        theme::outline(&painter, card, 12.0, line);
        let head = card.with_max_y(card.top() + OLD_PROJECT_HEAD);
        let toggled = self.old_head(ui, head, &block, accent);
        if toggled {
            let id = block.project.clone();
            if !self.stored.projects_closed.remove(&id) {
                self.stored.projects_closed.insert(id);
            }
        }
        if block.closed {
            self.draw_kept(ui, card, head, &block.kept);
            return;
        }
        if block.empty {
            self.old_empty(ui, card, head, &block);
            return;
        }
        let mut y = head.bottom();
        let width = card.width() - 10.0;
        let project = block.project.clone();
        for band in block.bands {
            let height = band.height();
            self.draw_old_band(ui, pos2(card.left() + 5.0, y), width, &project, band);
            y += height + OLD_GROUP_GAP;
        }
    }

    fn draw_kept(&mut self, ui: &mut Ui, card: Rect, head: Rect, kept: &[Thread]) {
        for (place, thread) in kept.iter().enumerate() {
            let row = Rect::from_min_size(
                pos2(card.left() + 9.0, head.bottom() + place as f32 * OLD_ROW + 1.0),
                vec2((card.width() - 18.0).max(40.0), 54.0),
            );
            self.reveal(ui, row, thread);
            if ui.is_rect_visible(row) {
                self.status.drawn.thread_rows = true;
                self.old_tab(ui, row, thread, old_look(thread.group()).1);
            }
        }
    }

    /// The name of the project. A click closes the card. Gives whether it was clicked, and not the plus.
    fn old_head(&mut self, ui: &mut Ui, head: Rect, block: &OldCard, accent: Option<Color32>) -> bool {
        let project = &block.project;
        let response = ui.interact(head, ui.scope_id().with(("old project", project)), Sense::click());
        let painter = ui.painter().clone();
        let hovered = self.switcher.is_none() && (response.hovered() || ui.rect_contains_pointer(head));
        if hovered {
            let pill = Rect::from_min_size(head.min + vec2(4.0, 4.0), vec2(head.width() - 8.0, OLD_PROJECT_HEAD - 8.0));
            let light = accent.map_or(theme::hover(), |color| tint(color, 0.16));
            theme::fill(&painter, pill, 8.0, light);
        }
        crate::keyboard::ring(&painter, &response, 12.0);
        let goal = f32::from(u8::from(!block.closed));
        let share = motion::toward(ui.ctx(), response.id.with("opens"), goal, motion::FOLD);
        let arrow = Icon::settled(&painter, pos2(head.right() - 16.0, head.center().y), 14.0);
        motion::chevron(&painter, arrow, 14.0, theme::muted(), share);

        let name = self.project_name(project);
        let plus_rect = square(head.right() - 50.0, head.center().y - 11.0, 22.0);
        let mut right = head.right() - 28.0;
        let mut on_plus = false;
        if hovered {
            let tip = format!("New thread in {name}");
            let button = icon_control(ui, plus_rect, &tip, icons::PLUS, 14.0, theme::muted());
            let button = if block.active { button.keys(self, &tip, "chat.new") } else { button.hint(tip) };
            on_plus = button.hovered();
            if button.clicked() {
                self.log_command("chat.new", None);
                self.new_agent_in(project);
            }
            right = plus_rect.left() - 4.0;
        }
        let waiting = self.shell.waiting(project);
        if waiting > 0 {
            right = old_waiting(&painter, right, head.center().y, waiting);
        }
        self.project_icon(ui, square(head.left() + 10.0, head.center().y - 8.0, 16.0), project);
        let color = if block.active || hovered { theme::text() } else { tint(theme::text(), 0.85) };
        let weight = if block.active { 600.0 } else { 500.0 };
        let room = (right - head.left() - 36.0).max(20.0);
        weighed(sm(color), weight).within(&painter, pos2(head.left() + 32.0, head.top() + 8.0), &name, room);
        let (enabled, open_now) = (ui.is_enabled(), !block.closed);
        let label = name.clone();
        response.widget_info(move || {
            let state = if open_now { "open" } else { "closed" };
            egui::WidgetInfo::selected(egui::Role::Button, enabled, open_now, format!("{label}, {state}"))
        });
        if !self.is_laptop(project)
            && let Some(tab) = self.stored.tabs.iter().find(|tab| &tab.project == project).map(|tab| tab.id.clone())
        {
            let menu = egui::Popup::context_menu(&response).frame(crate::title_menu::frame());
            menu.show(|ui| self.tab_menu(ui, &tab));
        }
        let origin = ui.input(|input| input.pointer.press_origin());
        let press_on_plus = origin.is_some_and(|pos| plus_rect.contains(pos));
        response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on_plus && !press_on_plus
    }

    fn old_empty(&mut self, ui: &mut Ui, card: Rect, head: Rect, block: &OldCard) {
        if !self.shell.loaded {
            return;
        }
        let place = Rect::from_min_size(pos2(card.left() + 5.0, head.bottom()), vec2(card.width() - 10.0, OLD_EMPTY));
        let response = ui.interact(place, ui.scope_id().with(("old empty", &block.project)), Sense::click());
        let name = self.project_name(&block.project);
        let text = if block.active { format!("No threads in {name} yet") } else { "No threads yet".into() };
        let color = if response.hovered() { theme::muted() } else { tint(theme::muted(), 0.6) };
        let galley = xs(color).lay(ui.painter(), &text, (place.width() - 16.0).max(20.0));
        ui.painter().galley(place.center() - galley.size() / 2.0, galley, color);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.log_command("chat.new", None);
            self.new_agent_in(&block.project);
        }
    }

    fn draw_old_band(&mut self, ui: &mut Ui, at: Pos2, width: f32, project: &str, band: OldBand) {
        let height = band.height();
        let panel = Rect::from_min_size(at, vec2(width, height));
        let (icon, color) = old_look(band.group);
        let painter = ui.painter().clone();
        let selected = band.shown.iter().any(|thread| self.is_thread_in_main(&thread.id));
        let (fill, line) = if selected { (0.18, 0.65) } else { (0.09, 0.25) };
        theme::fill(&painter, panel, 10.0, tint(color, fill));
        let bare = band.shown.is_empty();
        let head = if bare { panel } else { panel.with_max_y(panel.top() + OLD_HEAD) };
        let response = ui.interact(head, ui.scope_id().with(("old group", project, band.group)), Sense::click());
        if response.hovered() {
            let light = Rect::from_min_size(panel.min + vec2(4.0, 5.0), vec2(width - 8.0, OLD_HEAD - 6.0));
            theme::fill(&painter, light, 7.0, tint(color, 0.18));
        }
        theme::outline(&painter, panel, 10.0, tint(color, line));
        crate::keyboard::ring(&painter, &response, 10.0);
        icon.draw(&painter, Icon::settled(&painter, panel.min + vec2(20.0, 20.0), 14.0), 14.0, color);
        let weight = if selected { 600.0 } else { 500.0 };
        let name = weighed(sm(theme::text()), weight).at(&painter, panel.min + vec2(35.0, 10.0), band.group.name());
        let count = band.threads.len().to_string();
        let count_width =
            weighed(xs(tint(theme::text(), 0.7)), weight).at(&painter, panel.min + vec2(43.0 + name, 12.0), &count);
        let near = response.hovered() || ui.rect_contains_pointer(head);
        let can_archive = band.group == Group::Done && band.threads.iter().any(|thread| thread.outside.is_none());
        let place = square(panel.right() - 56.0, panel.top() + 6.0, 24.0);
        let show_archive = near && can_archive;
        if show_archive {
            self.archive_mark(ui, place, project);
        } else {
            self.old_group_keys(ui, &painter, panel, name + count_width, project, &band);
        }
        let share = band.share;
        let arrow = Icon::settled(&painter, pos2(panel.right() - 21.0, panel.top() + 20.0), 14.0);
        motion::chevron(&painter, arrow, 14.0, theme::muted(), share);
        let (enabled, open_now) = (ui.is_enabled(), !band.closed);
        let label = band.group.name();
        response.widget_info(|| {
            let state = if open_now { "open" } else { "closed" };
            egui::WidgetInfo::selected(egui::Role::Button, enabled, open_now, format!("{label}, {state}"))
        });
        let verb = if band.closed { "Expand" } else { "Collapse" };
        let hint = format!("{verb} {label}");
        let pressed_archive = ui.input(|input| input.pointer.press_origin().is_some_and(|pos| place.contains(pos)));
        if response.on_hover_cursor(CursorIcon::PointingHand).hint(hint).clicked() && !pressed_archive {
            turn_old_group(ui.ctx(), project, band.group);
        }
        self.old_rows(ui, panel, &band, color);
    }

    /// The thread tabs of one group. The open thread stays, and the others come out from under it.
    fn old_rows(&mut self, ui: &mut Ui, panel: Rect, band: &OldBand, color: Color32) {
        if band.shown.is_empty() {
            return;
        }
        let clip = ui.clip_rect();
        let begin = panel.top() + OLD_HEAD;
        // A row that has opened may leave its part of the panel. One that is still moving stays under what is above it.
        let within = |from: f32, to: f32| {
            let moves = band.share == 1.0 || from >= to;
            if moves && band.share > 0.0 {
                clip
            } else {
                clip.intersect(clip.with_min_y(begin + from).with_max_y(begin + to))
            }
        };
        let row_width = panel.width() - 8.0;
        for (place, thread) in band.shown.iter().enumerate() {
            let kept = band.stacked || band.selected == Some(place);
            let (top, from, to) = band.place(place);
            let row = Rect::from_min_size(pos2(panel.left() + 4.0, begin + top + 1.0), vec2(row_width, 54.0));
            self.reveal(ui, row, thread);
            ui.set_clip_rect(if kept { clip } else { within(from, to) });
            if ui.clip_rect().is_positive() && ui.is_rect_visible(row) {
                self.status.drawn.thread_rows = true;
                let opacity = ui.opacity();
                if !kept {
                    ui.multiply_opacity(band.share);
                }
                self.old_tab(ui, row, thread, color);
                ui.set_opacity(opacity);
            }
        }
        ui.set_clip_rect(clip);
    }

    /// The archive mark on Recently done. Gives whether the pointer is on it.
    fn archive_mark(&mut self, ui: &Ui, place: Rect, project: &str) -> bool {
        let name = "Move to Archive";
        let button = icon_control(ui, place, name, icons::ARCHIVE, 14.0, theme::muted()).hint(name);
        if button.clicked() {
            self.archive_done(project);
        }
        button.hovered() || button.clicked()
    }

    /// Moves the finished chats of one project into Archive.
    fn archive_done(&mut self, project: &str) {
        let ids: Vec<String> = self
            .shell
            .listed(std::slice::from_ref(&project), Group::Done)
            .into_iter()
            .filter(|thread| thread.outside.is_none())
            .map(|thread| thread.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.log_command("thread.settle", None);
        for id in ids {
            self.set_settled(&id, true);
        }
    }

    fn old_group_keys(&self, ui: &Ui, painter: &egui::Painter, panel: Rect, taken: f32, project: &str, band: &OldBand) {
        let active = self.project_id().as_deref() == Some(project);
        if !active || band.threads.is_empty() {
            return;
        }
        let response_hovered = ui.rect_contains_pointer(panel.with_max_y(panel.top() + OLD_HEAD));
        if !response_hovered && !self.reveals_keys() {
            return;
        }
        let Some((command, _)) = crate::commands::FIRST.iter().find(|(_, known)| *known == band.group) else { return };
        let keys = self.shortcuts.label(command);
        if keys.is_empty() {
            return;
        }
        let room = panel.width() - taken - 84.0;
        crate::bar::keys(painter, panel.right() - 36.0, panel.top() + 20.0, room, &keys, true);
    }

    fn reveal(&mut self, ui: &Ui, row: Rect, thread: &Thread) {
        if self.switcher.as_mut().is_some_and(|list| list.goes_to(&thread.id)) {
            ui.scroll_to_rect(row.expand(8.0), None);
        }
    }

    /// A thread tab: radius 6, filled with the color of its group.
    fn old_tab(&mut self, ui: &mut Ui, rect: Rect, thread: &Thread, color: Color32) {
        let response = ui.interact(rect, ui.scope_id().with(("thread", &thread.id)), Sense::click_and_drag());
        let hovered = self.switcher.is_none()
            && self.thread_drag.is_none()
            && (response.hovered() || ui.rect_contains_pointer(rect));
        let open = self.is_thread_in_main(&thread.id);
        let focused = open && self.focused_thread() == Some(thread.id.as_str());
        let draft = !open && self.has_draft(&thread.id);
        let painter = ui.painter().clone();
        if focused {
            theme::fill(&painter, rect, 6.0, tint(color, 0.35));
            theme::outline(&painter, rect, 6.0, tint(color, 0.8));
        } else if open {
            theme::fill(&painter, rect, 6.0, tint(color, 0.24));
            theme::outline(&painter, rect, 6.0, tint(color, 0.5));
        } else if hovered || self.is_marked(&thread.id) {
            theme::fill(&painter, rect, 6.0, tint(color, 0.18));
        } else if draft {
            theme::fill(&painter, rect, 6.0, tint(theme::warning(), 0.04));
        }
        crate::keyboard::ring(&painter, &response, 6.0);
        let title = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 32.0));
        let renames = self.rename_field(ui, title, &thread.id);
        let on_button = if renames { false } else { self.old_title(ui, &painter, rect, thread, color, hovered) };
        self.old_account(ui, &painter, rect, thread);
        if renames {
            return;
        }
        let is_own = thread.outside.is_none();
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        egui::Popup::context_menu(&response).show(|ui| match is_own {
            true => self.thread_menu(ui, &thread.id),
            false => self.outside_menu(ui, thread),
        });
        if hovered && !on_button {
            self.thread_card(ui, rect, thread);
        }
        if response.drag_started_by(egui::PointerButton::Primary) && self.thread_drag.is_none() && !on_button {
            self.thread_drag = Some(crate::multi::ThreadDrag {
                thread_id: thread.id.clone(),
                title: thread.title.clone(),
                project_id: thread.project_id.clone(),
            });
        }
        if response.clicked() && !on_button {
            self.switcher = None;
            if self.is_multi_chat() {
                self.select_thread_in_multi(&thread.id);
            } else {
                self.go_to_thread(&thread.id);
            }
        }
        if response.double_clicked() && is_own && !on_button {
            let text = thread.title.clone();
            self.renaming = Some(Renaming { thread: thread.id.clone(), text, started: false, tries: 0 });
        }
    }

    /// The title and its signs. Gives whether the mouse is on a button in the tab.
    fn old_title(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        thread: &Thread,
        color: Color32,
        hovered: bool,
    ) -> bool {
        let open = self.is_thread_in_main(&thread.id);
        let draft = !open && self.has_draft(&thread.id);
        let unread = thread.is_unread() && !open;
        let is_own = thread.outside.is_none();
        let archives = hovered && thread.group() != Group::Archive && is_own;
        let width = if archives {
            rect.width() - 44.0
        } else if unread || hovered {
            rect.width() - 34.0
        } else {
            rect.width() - 26.0
        };
        let mut left = 10.0;
        if let Some(warning) = self.cache_warning(thread) {
            icons::CLOCK.at(painter, rect.min + vec2(left, 12.0), 12.0, warning.color());
            left += 18.0;
        }
        let pinned = thread.pinned_at.map(|_| (icons::PIN, tint(theme::muted(), 0.65)));
        let unsent = draft.then_some((icons::SQUARE_PEN, theme::warning_text()));
        let mut on_button = false;
        for (icon, ink) in pinned.into_iter().chain(unsent) {
            if icon == icons::PIN {
                let spot = Rect::from_center_size(rect.min + vec2(left + 6.0, 18.0), vec2(16.0, 16.0));
                let spot = ui.interact(spot, ui.scope_id().with(("unpin", &thread.id)), Sense::click());
                let spot = spot.on_hover_cursor(CursorIcon::PointingHand);
                let spot = if open { spot.keys(self, "Unpin", "thread.pin") } else { spot.hint("Unpin") };
                on_button |= spot.hovered();
                if spot.clicked() {
                    let command = json!({ "type": "thread.unpin", "threadId": thread.id });
                    self.command("The thread was not unpinned", command);
                }
            }
            icon.at(painter, rect.min + vec2(left, 12.0), 12.0, ink);
            left += 18.0;
        }
        let room = if hovered && draft { width - 26.0 } else { width };
        let weight = match (open, unread) {
            (true, _) => 600.0,
            (_, true) => 500.0,
            _ => 400.0,
        };
        weighed(sm(theme::text()), weight).within(
            painter,
            rect.min + vec2(left, 8.0),
            &thread.title,
            (room - left).max(20.0),
        );
        if archives {
            let place = square(rect.right() - 30.0, rect.top() + 6.0, 24.0);
            let name = "Move to Archive";
            let button = icon_control(ui, place, name, icons::ARCHIVE, 14.0, theme::muted());
            let button = if open { button.keys(self, name, "thread.settle") } else { button.hint(name) };
            on_button |= button.hovered();
            if button.clicked() {
                self.log_command("thread.settle", None);
                self.set_settled(&thread.id, true);
            }
        } else if open {
            self.peek.record(rect, "thread.settle");
        }
        if hovered && draft {
            let cross = square(rect.right() - if archives { 56.0 } else { 36.0 }, rect.top() + 6.0, 24.0);
            let button = icon_button(ui, cross, "Discard draft", icons::X, 14.0, theme::muted());
            on_button |= button.hovered();
            if button.clicked() {
                self.discard_draft(&thread.id);
            }
        } else if unread && !archives {
            painter.circle_filled(pos2(rect.right() - 14.0, rect.top() + 18.0), 4.0, color);
        }
        on_button
    }

    fn old_account(&self, ui: &Ui, painter: &egui::Painter, rect: Rect, thread: &Thread) {
        let mut x = rect.left() + 10.0;
        let line = rect.top() + 30.0;
        if thread.reason().is_none() {
            let account = match &thread.outside {
                Some(outside) => outside.agent.clone(),
                None => {
                    let known = Some(&thread.provider_instance_id).filter(|id| !id.is_empty());
                    self.config.account_name(known.unwrap_or(&thread.model_selection.instance_id))
                }
            };
            if !account.is_empty() {
                x += xs(theme::muted()).within(painter, pos2(x, line), &account, 110.0) + 6.0;
                x += xs(theme::muted()).at(painter, pos2(x, line), "·") + 6.0;
            }
        }
        self.old_line(ui, painter, pos2(x, line), (rect.right() - x - 8.0).max(20.0), thread);
    }

    /// The short state on the second line of an old tab: a badge or an icon, then a few words.
    fn old_line(&self, ui: &Ui, painter: &egui::Painter, at: Pos2, width: f32, thread: &Thread) {
        let status = thread.status();
        let center = at + vec2(7.0, 8.0);
        let round = |ink: Color32, sign: &str| {
            painter.circle_filled(center, 6.4, ink);
            let sign = xs(theme::surface()).size(10.0, 10.0).weight(800.0).lay(painter, sign, 20.0);
            painter.galley(center - sign.size() / 2.0, sign, theme::surface());
        };
        let room = (width - 18.0).max(20.0);
        let (text, ink) = match status {
            Status::Ready => {
                xs(theme::muted()).within(painter, at, &clock::ago(thread.active_at(), self.now), width);
                return;
            }
            Status::Approval => {
                icons::SHIELD.draw(painter, center, 14.0, theme::warning_text());
                ("Approval".to_owned(), theme::warning_text())
            }
            Status::Input | Status::Action => {
                round(theme::warning(), "?");
                let word = if status == Status::Input { "Input" } else { "Action" };
                (word.to_owned(), theme::warning())
            }
            Status::Request => {
                round(theme::warning(), "?");
                ("Request".to_owned(), theme::warning())
            }
            Status::Failed => {
                round(theme::error_text(), "!");
                ("Failed".to_owned(), theme::error_text())
            }
            Status::Limited => {
                round(theme::warning_text(), "!");
                ("Limited".to_owned(), theme::warning_text())
            }
            Status::Stopped => {
                round(theme::warning(), "!");
                ("Stopped".to_owned(), theme::warning())
            }
            Status::Asks | Status::Unfinished => {
                round(theme::warning(), if status == Status::Asks { "?" } else { "!" });
                let why = thread.reason().unwrap_or_default();
                weighed(xs(theme::warning()), 500.0).within(painter, at + vec2(18.0, 0.0), &why, room);
                return;
            }
            Status::Unchecked => {
                round(theme::warning(), "?");
                ("Not checked".to_owned(), theme::warning())
            }
            Status::Checking | Status::Waiting => {
                icons::CLOCK.draw(painter, center, 14.0, theme::muted());
                let word = if status == Status::Checking { "Checking" } else { "Waiting" };
                (word.to_owned(), theme::muted())
            }
            Status::Preparing | Status::Working => {
                crate::spark::moving_star_sized(ui, center, 5.0, theme::info_text());
                self.live_sidebar_line(ui, at + vec2(18.0, 0.0), room, weighed(xs(theme::info_text()), 500.0), thread);
                return;
            }
        };
        weighed(xs(ink), 500.0).within(painter, at + vec2(18.0, 0.0), &text, room);
    }

    /// Whether Ctrl+Tab is at this thread now.
    fn is_marked(&self, thread: &str) -> bool {
        self.switcher.as_ref().is_some_and(|list| list.marked() == Some(thread))
    }

    /// The agent asks for something that a yes or a no answers.
    fn can_answer(&self, thread: &Thread) -> bool {
        let request = thread.pending_runtime_request.as_ref().filter(|_| thread.status() == Status::Approval);
        request.is_some_and(|request| !request.id.is_empty() && !self.answered.contains(&request.id))
    }

    pub fn row(&mut self, ui: &mut Ui, rect: Rect, thread: &Thread, open: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("thread", &thread.id)), Sense::click_and_drag());
        // Also over the small buttons in the row, which take the hover away from it. While Ctrl+Tab goes through the list
        // only its row is lit, wherever the mouse rests.
        let hovered = self.switcher.is_none()
            && self.thread_drag.is_none()
            && (response.hovered() || ui.rect_contains_pointer(rect));
        // The words of the open thread are on the screen.
        let draft = !open && self.has_draft(&thread.id);
        let painter = ui.painter().clone();
        if open {
            let focused = self.focused_thread() == Some(thread.id.as_str());
            theme::fill(&painter, rect, 10.0, tint(theme::text(), if focused { 0.15 } else { 0.09 }));
            crate::glass::edge(&painter, rect, 10.0);
        } else if hovered || self.is_marked(&thread.id) {
            theme::fill(&painter, rect, 10.0, theme::hover());
        }
        crate::keyboard::ring(&painter, &response, 10.0);

        let studio = self.is_studio();
        let faded = thread.is_archived();
        let before = ui.opacity();
        ui.multiply_opacity(if faded { 0.6 } else { 1.0 });
        if studio {
            self.state_sign(ui, rect.min + vec2(15.0, 18.0), thread);
        }
        let left = rect.left() + if studio { SHORT_WORDS } else { WORDS };
        let right = rect.right() - 10.0;
        let unread = thread.is_unread() && !open;

        // The title of the thread, and what there is to say about it in signs.
        let when = clock::ago(thread.active_at(), self.now);
        let when = xs(theme::muted()).lay(&painter, &when, 60.0);
        let is_own = thread.outside.is_none();
        let archives = hovered && !faded && is_own;
        let mut end = right;
        let mut on_button = false;
        if archives {
            let place = square(right - 24.0, rect.top() + 5.0, 24.0);
            let name = "Move to Archive";
            let button = icon_control(ui, place, name, icons::ARCHIVE, 14.0, theme::muted());
            let button = if open { button.keys(self, name, "thread.settle") } else { button.hint(name) };
            on_button = button.hovered();
            if button.clicked() {
                self.log_command("thread.settle", None);
                self.set_settled(&thread.id, true);
            }
            end = place.left() - 2.0;
            if draft {
                let place = square(end - 24.0, rect.top() + 5.0, 24.0);
                let cross = icon_button(ui, place, "Discard draft", icons::X, 14.0, theme::muted());
                on_button |= cross.hovered();
                if cross.clicked() {
                    self.discard_draft(&thread.id);
                }
                end = place.left() - 2.0;
            }
        } else {
            if open && is_own {
                self.peek.record(rect, "thread.settle");
            }
            end -= when.size().x;
            painter.galley(pos2(end, rect.top() + 10.0), when, theme::muted());
            end -= 8.0;
        }
        let mut signs = Vec::new();
        if let Some(warning) = self.cache_warning(thread) {
            signs.push((icons::CLOCK, warning.color()));
        }
        if thread.pinned_at.is_some() {
            signs.push((icons::PIN, tint(theme::muted(), 0.8)));
        }
        if draft {
            signs.push((icons::SQUARE_PEN, theme::warning_text()));
        }
        let room = end - left - signs.len() as f32 * 17.0;
        let weight = if unread || open { 650.0 } else { 520.0 };
        let renames = self.renaming.as_ref().is_some_and(|it| it.thread == thread.id);
        let name = if renames { "" } else { &thread.title };
        let bold = sm(theme::text()).weight(weight);
        let mut x = left + bold.within(&painter, pos2(left, rect.top() + 8.0), name, room) + 6.0;
        for (icon, color) in signs {
            let spot = Rect::from_center_size(pos2(x + 6.0, rect.top() + 18.0), vec2(16.0, 16.0));
            if icon == icons::PIN {
                let spot = ui.interact(spot, ui.scope_id().with(("unpin", &thread.id)), Sense::click());
                let spot = spot.on_hover_cursor(CursorIcon::PointingHand);
                let spot = if open { spot.keys(self, "Unpin", "thread.pin") } else { spot.hint("Unpin") };
                if spot.clicked() {
                    let command = json!({ "type": "thread.unpin", "threadId": thread.id });
                    self.command("The thread was not unpinned", command);
                }
            }
            icon.draw(&painter, spot.center(), 12.0, color);
            x += 17.0;
        }

        let line = rect.top() + 1.0;
        let title = Rect::from_min_max(pos2(left - 9.0, line), pos2(rect.right() + 6.0, line + 35.0));
        let renames = self.rename_field(ui, title, &thread.id);
        if unread {
            let at = if studio { vec2(rect.width() - 14.0, 36.0) } else { vec2(8.5, 18.5) };
            painter.circle_filled(rect.min + at, 3.5, theme::focus_line());
        }
        if studio {
            let room = right - left - if unread { 14.0 } else { 0.0 };
            if matches!(thread.status(), Status::Working | Status::Preparing) {
                self.live_sidebar_line(ui, pos2(left, rect.top() + 28.0), room, xs(theme::muted()), thread);
            } else {
                let (_, words) = self.standing(thread);
                xs(theme::muted()).within(&painter, pos2(left, rect.top() + 28.0), &words, room);
            }
        } else {
            self.row_status(ui, pos2(left, rect.top() + 29.0), right - left, thread);
        }
        ui.set_opacity(before);
        if self.can_answer(thread) {
            on_button |= self.answers(ui, pos2(left, rect.top() + if studio { SHORT } else { ROW } - 6.0), thread);
        }
        if renames {
            return;
        }

        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        egui::Popup::context_menu(&response).show(|ui| match is_own {
            true => self.thread_menu(ui, &thread.id),
            false => self.outside_menu(ui, thread),
        });
        // The words of the button stand where the card would be.
        if hovered && !on_button {
            self.thread_card(ui, rect, thread);
        }
        if response.drag_started_by(egui::PointerButton::Primary) && self.thread_drag.is_none() && !on_button {
            self.thread_drag = Some(crate::multi::ThreadDrag {
                thread_id: thread.id.clone(),
                title: thread.title.clone(),
                project_id: thread.project_id.clone(),
            });
        }
        if response.clicked() {
            self.switcher = None;
            if self.is_multi_chat() {
                self.select_thread_in_multi(&thread.id);
            } else {
                self.go_to_thread(&thread.id);
            }
        }
        if response.double_clicked() && is_own {
            let text = thread.title.clone();
            self.renaming = Some(Renaming { thread: thread.id.clone(), text, started: false, tries: 0 });
        }
    }

    /// Yes and no for an agent that wants to do something, without opening its thread. Gives whether the mouse is there.
    fn answers(&mut self, ui: &Ui, at: Pos2, thread: &Thread) -> bool {
        let Some(request) = thread.pending_runtime_request.as_ref().map(|request| request.id.clone()) else {
            return false;
        };
        let mut left = at.x;
        let mut over = false;
        for (name, decision) in [("Allow", "accept"), ("No", "decline")] {
            let words = sm(theme::text()).size(13.0, 18.0).weight(600.0).lay(ui.painter(), name, 80.0);
            let rect = Rect::from_min_size(pos2(left, at.y), vec2(words.size().x + 24.0, 28.0));
            let response = ui.interact(rect, ui.scope_id().with((name, &request)), Sense::click());
            let fill = if response.hovered() { 0.2 } else { 0.12 };
            theme::fill(ui.painter(), rect, 8.0, tint(theme::text(), fill));
            crate::keyboard::ring(ui.painter(), &response, 8.0);
            ui.painter().galley(rect.center() - words.size() / 2.0, words, theme::text());
            let enabled = ui.is_enabled();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
            over |= response.hovered();
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.answered.insert(request.clone());
                self.decide_for(&thread.id, &request, decision);
            }
            left = rect.right() + 6.0;
        }
        over
    }

    /// What there is to know about a thread, beside its row once the mouse stays there.
    fn thread_card(&self, ui: &mut Ui, row: Rect, thread: &Thread) {
        let note = egui::Id::unique("thread card");
        let now = ui.input(|input| input.time);
        let (shown, since) = ui.data(|data| data.get_temp::<(String, f64)>(note)).unwrap_or_default();
        // The note of a row that the mouse left some time ago is old, although it is the same row.
        let last = ui.data(|data| data.get_temp::<f64>(note)).unwrap_or_default();
        let since = if shown == thread.id && now - last < 0.3 { since } else { now };
        ui.data_mut(|data| {
            data.insert_temp(note, (thread.id.clone(), since));
            data.insert_temp(note, now);
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let pressed = ui.input(|input| input.pointer.any_down());
        if now - since < CARD_WAIT || pressed || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        let Some(project) = self.shell.project(&thread.project_id) else { return };
        let branch = thread.branch.clone().or_else(|| {
            let folder = thread.worktree_path.as_ref().unwrap_or(&project.workspace_root);
            self.branches.current_of(folder)
        });
        let choice = &thread.model_selection;
        let mut lines = vec![(None, self.project_name(&thread.project_id), tint(theme::text(), 0.75))];
        if !self.config.machine.is_empty() {
            lines.push((Some(icons::SERVER), self.config.machine.clone(), tint(theme::text(), 0.75)));
        }
        lines.extend(branch.map(|branch| (Some(icons::GIT_BRANCH), branch, theme::muted())));
        lines.extend(thread.reason().map(|why| (Some(icons::MESSAGE_CIRCLE_QUESTION_MARK), why, theme::warning())));
        let model = self.model_name(choice);
        let model = model.trim_start_matches("Claude ").to_owned();
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("thread card"));
        let painter = ui.ctx().layer_painter(layer);
        let title = xs(theme::text()).weight(500.0).lay(&painter, &thread.title, 312.0);
        let lay = |text: &str, color: Color32| xs(color).lay(&painter, text, 292.0);
        let lines: Vec<_> = lines.into_iter().map(|(icon, text, color)| (icon, lay(&text, color))).collect();
        let model = lay(&model, tint(theme::text(), 0.75));
        let words = lines.iter().map(|(_, words)| words).chain([&model]).map(|words| words.size().x + 22.0);
        let width = words.fold(title.size().x, f32::max) + 26.0;
        let height = 43.0 + (lines.len() + 1) as f32 * 22.0;
        let most = ui.ctx().content_rect().bottom() - height - 8.0;
        let card = Rect::from_min_size(pos2(row.right() + 4.0, row.top().min(most)), vec2(width, height));
        theme::float(&painter, card, 12.0);
        painter.galley(card.min + vec2(13.0, 12.0), title, theme::text());
        let mut line = card.top() + 36.0;
        for (icon, words) in lines {
            match icon {
                Some(icon) => icon.at(&painter, pos2(card.left() + 15.0, line + 2.0), 12.0, theme::muted()),
                None => {
                    let mut above = ui.new_child(egui::UiBuilder::new().layer_id(layer));
                    above.set_clip_rect(card);
                    self.project_icon(&above, square(card.left() + 15.0, line + 2.0, 12.0), &thread.project_id);
                }
            }
            painter.galley(pos2(card.left() + 35.0, line), words, theme::text());
            line += 22.0;
        }
        self.provider_mark(&painter, pos2(card.left() + 21.0, line + 8.0), 12.0, &choice.instance_id, true);
        painter.galley(pos2(card.left() + 35.0, line), model, theme::text());
    }

    /// Where the agent stands: the color of its sign, if it has one, and a few words.
    fn standing(&self, thread: &Thread) -> (Option<Color32>, String) {
        let status = thread.status();
        let account = || {
            let known = Some(&thread.provider_instance_id).filter(|id| !id.is_empty());
            self.config.account_name(known.unwrap_or(&thread.model_selection.instance_id))
        };
        let since = thread.activity_run_started_at.or(thread.latest_run_started_at);
        let running = || since.map(|since| format!(" for {}", clock::running(since, self.now))).unwrap_or_default();
        match status {
            Status::Ready => (None, thread.outside.as_ref().map_or_else(account, |outside| outside.agent.clone())),
            Status::Approval => (Some(theme::meter_warning()), "Wants your permission".into()),
            Status::Input => (Some(theme::meter_warning()), "Has a question for you".into()),
            Status::Action => (Some(theme::meter_warning()), "Needs you to do something".into()),
            Status::Request => (Some(theme::meter_warning()), "A guest wrote a message".into()),
            Status::Asks | Status::Unfinished => (Some(theme::meter_warning()), thread.reason().unwrap_or_default()),
            Status::Unchecked => (Some(theme::meter_warning()), "Not checked".into()),
            Status::Failed => {
                let why = thread.last_error.as_deref().map(str::trim).filter(|why| !why.is_empty());
                (Some(theme::error()), why.unwrap_or("Failed").lines().next().unwrap_or_default().into())
            }
            Status::Limited => (Some(theme::error()), format!("{} reached its limit", account())),
            Status::Stopped => (Some(theme::meter_warning()), "Stopped".into()),
            Status::Checking => (None, "Checking".into()),
            Status::Waiting => (None, "Waiting".into()),
            Status::Preparing => (Some(theme::info()), "Preparing".into()),
            Status::Working => (Some(theme::info()), format!("Working{}", running())),
        }
    }

    /// The live verb and elapsed time for a running thread in the sidebar, synced with its conversation.
    fn live_sidebar_words(&self, thread: &Thread) -> (String, String) {
        let since = thread.activity_run_started_at.or(thread.latest_run_started_at);
        let seconds = since.map_or(0, |since| (self.now - since).max(0) / 1000);
        let word = if thread.status() == Status::Preparing {
            "Preparing…".to_owned()
        } else {
            let run = thread.active_run_id.as_deref().or(thread.latest_run_id.as_deref()).unwrap_or(&thread.id);
            format!("{}…", crate::spark::word(run, seconds))
        };
        let elapsed = since.map(|since| clock::running(since, self.now)).unwrap_or_default();
        (word, elapsed)
    }

    /// Draws the shimmering live verb and elapsed timer on one sidebar line, keeping its existing text style.
    fn live_sidebar_line(&self, ui: &Ui, at: Pos2, width: f32, look: theme::Type, thread: &Thread) {
        let (word, elapsed) = self.live_sidebar_words(thread);
        let end = crate::spark::moving_word_within(ui, at, look, &word, width);
        let room = width - end - 5.0;
        if !elapsed.is_empty() && room > 14.0 {
            look.within(ui.painter(), pos2(at.x + end + 5.0, at.y), &elapsed, room);
        }
    }

    fn row_status(&self, ui: &Ui, at: Pos2, width: f32, thread: &Thread) {
        let (sign, words) = self.standing(thread);
        let mut left = at.x;
        if let Some(color) = sign {
            dot(ui, pos2(left + 4.5, at.y + 8.5), color, thread);
            left += 15.0;
        }
        let room = (at.x + width - left).max(20.0);
        if matches!(thread.status(), Status::Working | Status::Preparing) {
            self.live_sidebar_line(ui, pos2(left, at.y), room, xs(theme::muted()).size(12.5, 17.0), thread);
        } else {
            xs(theme::muted()).size(12.5, 17.0).within(ui.painter(), pos2(left, at.y), &words, room);
        }
    }

    /// The sign before a short row. An agent that is done has one too: green until its words were read.
    fn state_sign(&self, ui: &Ui, center: Pos2, thread: &Thread) {
        let rests = if thread.is_unread() { theme::success() } else { tint(theme::muted(), 0.45) };
        dot(ui, center, self.standing(thread).0.unwrap_or(rests), thread);
    }
}

fn dot(ui: &Ui, center: Pos2, color: Color32, thread: &Thread) {
    if matches!(thread.status(), Status::Working | Status::Preparing) {
        crate::spark::moving_star_sized(ui, center, 4.8, color);
    } else {
        ui.painter().circle_filled(center, 4.0, color);
    }
}

/// Below the name of its project.
#[cfg(test)]
pub fn first_thread_y() -> f32 {
    HEADER + TOOLS + 4.0 + crate::outside::HEAD + ROW / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn a_new_thread_keeps_an_account_that_is_nearly_used() {
        let (mut app, _wire) = crate::app::fake::window();
        let provider = |id: &str, used: u32| {
            json!({ "instanceId": id, "driver": "claudeAgent", "enabled": true, "installed": true, "auth": {},
                "usageLimits": { "windows": [{ "id": "five_hour", "usedPercent": used }] } })
        };
        app.config.providers = vec![provider("i", 97), provider("j", 10)];
        assert_eq!(app.new_model().instance_id, "i");
        let choice = |id: &str| json!({ "instanceId": id, "model": "m" });
        app.config.settings = json!({ "accountPriority": [choice("i"), choice("j")] });
        assert_eq!(app.new_model().instance_id, "i", "the order is only for the eye");
    }

    struct Mouse {
        time: f64,
    }

    impl Mouse {
        fn draw(&mut self, app: &mut App, after: f64, events: Vec<Event>) {
            self.time += after;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = RawInput { screen_rect, events, time: Some(self.time), ..RawInput::default() };
            let ctx = app.ctx.clone();
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        }

        fn click(&mut self, app: &mut App, pos: Pos2, after: f64) {
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.draw(app, after, vec![Event::PointerMoved(pos)]);
            self.draw(app, 0.01, vec![press(true)]);
            self.draw(app, 0.01, vec![press(false)]);
        }
    }

    /// The window with this many finished threads of project `p`. `a` is the open one.
    fn with_threads(count: usize) -> App {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        let model = app.shell.threads["a"].clone();
        app.shell.threads.retain(|id, _| id == "a");
        for number in 1..count {
            let id = format!("t{number}");
            app.shell.threads.insert(id.clone(), Thread { id, ..model.clone() });
        }
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        app.shell.loaded = true;
        app
    }

    fn shown(app: &mut App) -> Mouse {
        let mut mouse = Mouse { time: 1.0 };
        mouse.draw(app, 0.0, Vec::new());
        mouse.draw(app, 1.0, Vec::new());
        mouse
    }

    const X: f32 = crate::rail::RAIL + 150.0;

    #[test]
    fn who_needs_the_person_comes_first() {
        let mut app = with_threads(4);
        app.shell.threads.get_mut("t1").unwrap().status = "running".into();
        app.shell.threads.get_mut("t2").unwrap().status = "interrupted".into();
        app.shell.threads.get_mut("t3").unwrap().settled_at = Some(1);
        let mut mouse = shown(&mut app);
        let rows = |app: &App| app.rows.keys();
        assert_eq!(rows(&app), ["t2", "t1", "a"]);
        app.archive_open = true;
        mouse.draw(&mut app, 1.0, Vec::new());
        assert_eq!(rows(&app), ["t2", "t1", "a", "t3"]);
    }

    #[test]
    fn a_row_under_the_mouse_has_a_button_for_the_archive() {
        for archived in [false, true] {
            let mut app = with_threads(3);
            app.show_draft();
            app.archive_open = true;
            if archived {
                app.shell.threads.values_mut().for_each(|thread| thread.settled_at = Some(1));
            }
            let mut mouse = shown(&mut app);
            let above = if archived { MORE } else { crate::outside::HEAD };
            let at = pos2(crate::rail::RAIL + crate::app::SIDEBAR - 30.0, HEADER + TOOLS + above + 22.0);
            mouse.click(&mut app, at, 0.5);
            // In Archive there is no such button, so the click opens the thread.
            assert_eq!((app.undo.list(app.now).len(), app.open.is_some()), (usize::from(!archived), archived));
        }
    }

    #[test]
    fn an_agent_gets_its_yes_from_the_row_without_being_opened() {
        let (mut app, mut wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        let asks = crate::model::Pending { id: "q1".into(), kind: "command_approval".into() };
        app.shell.threads.get_mut("b").unwrap().pending_runtime_request = Some(asks);
        app.shell.loaded = true;
        let mut mouse = shown(&mut app);
        assert_eq!(app.rows.keys()[0], "b");
        let at = pos2(crate::rail::RAIL + 8.0 + WORDS + 20.0, HEADER + TOOLS + 5.0 + crate::outside::HEAD + ROW + 6.0);
        mouse.click(&mut app, at, 0.5);
        let (_, sent) = wire.asked("orchestration.dispatchCommand");
        assert_eq!((sent["threadId"].as_str(), sent["decision"].as_str()), (Some("b"), Some("accept")), "{sent}");
        assert_eq!(app.open.as_deref(), Some("a"));
        assert!(!app.can_answer(&app.shell.threads["b"].clone()), "it is asked only once");
    }

    #[test]
    fn clicking_a_thread_in_another_open_project_switches_the_project() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        app.shell.loaded = true;
        assert_eq!((app.stored.active.as_deref(), app.open.as_deref()), (Some("p"), Some("a")));
        let mut mouse = shown(&mut app);
        // Below the names of both projects.
        let place = app.rows.keys().iter().position(|id| id == "c").unwrap() as f32;
        mouse.click(&mut app, pos2(X, first_thread_y() + crate::outside::HEAD + place * ROW), 0.5);
        assert_eq!((app.stored.active.as_deref(), app.open.as_deref()), (Some("q"), Some("c")));
        // Only the agents of the project in front.
        app.show_all_projects(false);
        mouse.draw(&mut app, 1.0, Vec::new());
        assert_eq!(app.rows.keys(), ["c"]);
    }

    #[test]
    fn your_window_opens_a_thread_from_its_tab() {
        let mut app = with_threads(2);
        app.stored.look = crate::look::Choice::yours();
        let mut mouse = shown(&mut app);
        assert!(app.status.drawn.thread_rows);
        let row = crate::tabs::TABS + SHORT_TOOLS + 34.0 + OLD_PROJECT_HEAD + OLD_HEAD + 1.0 + OLD_ROW;
        mouse.click(&mut app, pos2(80.0, row + 20.0), 0.5);
        assert_eq!(app.open.as_deref(), Some("t1"));
    }

    #[test]
    fn an_old_group_folds_around_its_open_thread() {
        let app = with_threads(1);
        let model = app.shell.threads["a"].clone();
        let thread = |id: &str| Thread { id: id.into(), ..model.clone() };
        let shown: Vec<Thread> = (0..4).map(|number| thread(&format!("t{number}"))).collect();
        let mut band = OldBand {
            group: Group::Done,
            threads: shown.clone(),
            shown,
            closed: false,
            selected: Some(2),
            stacked: false,
            above: 2.0 * OLD_ROW,
            below: OLD_ROW,
            share: 1.0,
        };
        assert_eq!(band.height(), OLD_HEAD + 4.0 * OLD_ROW + 4.0);
        assert_eq!(band.place(2).0, 2.0 * OLD_ROW);
        band.share = 0.5;
        // The open thread moves up with the rows above it, instead of staying on the third line until the panel cuts it off.
        assert_eq!(band.place(2).0, OLD_ROW);
        assert_eq!(band.place(0).0, -OLD_TRAVEL * 0.5);
        assert_eq!((band.place(0).1, band.place(0).2), (0.0, OLD_ROW));
        let (top, from, to) = band.place(3);
        assert_eq!((from, to), (band.after(), band.after() + band.below * band.share));
        assert!(top < from, "{top} should come out from under the open thread at {from}");
        assert_eq!(band.height(), OLD_HEAD + 2.0 * OLD_ROW + OLD_ROW * 0.5 + 4.0);
    }

    #[test]
    fn a_running_thread_in_the_sidebar_uses_the_synced_live_word() {
        let mut app = with_threads(2);
        app.now = 25_000;
        let running = app.shell.threads.get_mut("t1").unwrap();
        running.status = "running".into();
        running.active_run_id = Some("run-7".into());
        running.activity_run_started_at = Some(10_000);
        let thread = running.clone();
        let (word, elapsed) = app.live_sidebar_words(&thread);
        assert_eq!(word, format!("{}…", crate::spark::word("run-7", 15)));
        assert_eq!(elapsed, "15s");
        // Drawing the sidebar with a running thread requests the next animation frame.
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
        let input = RawInput { screen_rect, time: Some(1.0), ..RawInput::default() };
        let mut output = app.ctx.clone().run_ui(input, |ui| app.window(ui));
        output.textures_delta.clear();
        let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(delay <= std::time::Duration::from_millis(120), "{delay:?}");
    }
}
