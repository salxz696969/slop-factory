//! The list of threads in its four groups. Each group is a panel in its own color.

use crate::actions::{Done, Renaming};
use crate::app::{App, FOOTER, HEADER};
use crate::bar::{icon_button, icon_control, square};
use crate::clock;
use crate::model::{Group, ModelSelection, Status, Thread};
use crate::motion;
use crate::pages::Sheet;
use crate::rows::Place;
use crate::theme::{self, ICON, Icon, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

/// Recently done starts this short, so that the groups below stay in view.
const SHOWN_DONE: usize = 4;
const HEAD: f32 = 36.0;
const ROW: f32 = 56.0;
const MORE: f32 = 34.0;
/// The rows of a group that opens or closes move at most this far.
const TRAVEL: f32 = 40.0;
/// So many seconds the mouse stays on a row before its card shows.
const CARD_WAIT: f64 = 0.5;

fn look(group: Group) -> (Icon, Color32) {
    match group {
        Group::Done => (icons::CHECK, theme::SUCCESS),
        Group::Input => (icons::MESSAGE_CIRCLE_QUESTION_MARK, theme::WARNING),
        Group::Working => (icons::LOADER, theme::INFO),
        Group::Archive => (icons::ARCHIVE, theme::GRAY),
    }
}

/// One group of the list, before it is drawn.
struct Part<'a> {
    group: Group,
    key: String,
    threads: &'a [Thread],
    shown: Vec<&'a Thread>,
    /// How many are behind "Show more".
    hidden: usize,
    closed: bool,
    /// How far it is open, from 0 to 1, while it opens or closes.
    open: f32,
    /// The place of the open thread among the shown ones. Its row stays when the group is closed.
    selected: Option<usize>,
    /// The group is closed, but Ctrl+Tab is at one of its rows. That and the row of the open thread show.
    stacked: bool,
    /// The height of the rows above and below that one. Without it all are below.
    above: f32,
    below: f32,
}

impl Part<'_> {
    /// Where the row of the open thread begins, below the head.
    fn kept(&self) -> f32 {
        self.above * self.open
    }

    /// Where the rows below that one begin.
    fn after(&self) -> f32 {
        if self.stacked {
            return self.shown.len() as f32 * ROW;
        }
        self.kept() + if self.selected.is_some() { ROW } else { 0.0 }
    }

    fn height(&self) -> f32 {
        HEAD + self.after() + self.below * self.open + 4.0
    }

    /// Where a row stands below the head, and the part of the panel in which it shows. While the group opens,
    /// the rows come out from under what is above them.
    fn row(&self, number: usize) -> (f32, f32, f32) {
        let natural = number as f32 * ROW;
        if self.stacked {
            return (natural, 0.0, self.after());
        }
        let behind = |height: f32| (1.0 - self.open) * height.min(TRAVEL);
        match self.selected {
            Some(kept) if number == kept => (self.kept(), self.kept(), self.after()),
            Some(kept) if number < kept => (natural - behind(self.above), 0.0, self.kept()),
            _ => {
                let first = self.selected.map_or(0.0, |kept| (kept + 1) as f32 * ROW);
                let end = self.after() + self.below * self.open;
                (self.after() + natural - first - behind(self.below), self.after(), end)
            }
        }
    }
}

impl App {
    fn is_usable(&self, choice: &ModelSelection) -> bool {
        self.config.provider(&choice.instance_id).is_some_and(|provider| provider["enabled"] == true)
    }

    /// The account and model that the settings of the project or of all want for new threads.
    pub fn set_model(&self) -> Option<ModelSelection> {
        let project = self.project_id().and_then(|id| self.shell.project(&id)?.default_model_selection.clone());
        let usual = || serde_json::from_value(self.config.settings["defaultModelSelection"].clone()).ok();
        project.or_else(usual).filter(|choice| self.is_usable(choice))
    }

    /// The account and model a new thread starts with, when no other thread was open before.
    pub fn new_model(&self) -> ModelSelection {
        self.with_enough_left(self.wanted_model())
    }

    /// Another account of the list in the settings, when this one is nearly used.
    pub fn with_enough_left(&self, wanted: ModelSelection) -> ModelSelection {
        if self.config.settings["accountPriority"].as_array().is_none_or(Vec::is_empty) {
            return wanted;
        }
        let project = self.project_id().unwrap_or_default();
        let choice = serde_json::to_value(&wanted).unwrap_or_default();
        let (settings, providers) = (&self.config.settings, &self.config.providers);
        slop_factory_server::for_new_thread(settings, providers, &project, &choice)
            .and_then(|next| serde_json::from_value(next).ok())
            .unwrap_or(wanted)
    }

    fn wanted_model(&self) -> ModelSelection {
        let latest = || self.shell.threads.values().max_by_key(|thread| thread.created_at);
        let latest = || {
            latest()
                .map(|thread| crate::context::without_own_size(&thread.model_selection))
                .filter(|choice| self.is_usable(choice))
        };
        self.set_model().or_else(latest).unwrap_or_else(|| {
            let first = self.config.providers.iter().find(|provider| provider["enabled"] == true);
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

    pub fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let (band, foot) = (area.top() + HEADER, area.bottom() - FOOTER);
        let list = Rect::from_min_max(pos2(area.left(), band), pos2(area.right() - 1.0, foot));
        let shades = self.shades();
        theme::fill(ui.painter(), area, 0.0, theme::SIDEBAR);
        // Over the chat it covers what is below it, and beside it this is the same once more.
        shades.paint_band(ui.painter(), area);
        let edge = |from: f32, to: f32| Rect::from_min_max(pos2(area.right() - 1.0, from), pos2(area.right(), to));
        theme::fill(ui.painter(), edge(area.top(), band), 0.0, shades.band_line);
        theme::fill(ui.painter(), edge(band, area.bottom()), 0.0, theme::SIDEBAR.blend(tint(TEXT, 0.08)));
        let Some(project) = self.project_id() else { return };

        let top = area.top();
        self.search_field(ui, area, &project);
        if icon_control(ui, square(219.0, top + 12.0, 28.0), "New thread", icons::SQUARE_PEN, 16.0, ICON)
            .on_hover_text(self.with_keys("New thread", "chat.new"))
            .clicked()
        {
            self.log_command("chat.new", None);
            self.show_draft();
        }

        for (left, sheet, icon, command) in [
            (10.0, Sheet::Settings, icons::SETTINGS, "settings.open"),
            (46.0, Sheet::Activity, icons::ACTIVITY, "activity.open"),
        ] {
            if icon_control(ui, square(left, foot + 5.5, 28.0), sheet.name(), icon, 16.0, ICON)
                .on_hover_text(self.with_keys(sheet.name(), command))
                .clicked()
            {
                self.open_sheet(sheet);
            }
        }
        // A release of T3 Code was reviewed. The settings lead to its page.
        let news = motion::shows(ui.ctx(), ui.scope_id().with("news"), self.has_upstream_news(), motion::NOTE);
        ui.painter().circle_filled(pos2(33.0, foot + 10.5), 3.0, tint(theme::PRIMARY, news));

        let mut end = area.right() - 9.0;
        if self.pressure_warning(ui, end, foot + 5.5) {
            end -= 32.0;
        }
        // The button for taking something back has the place of the update for some seconds.
        if !self.undo_button(ui, Rect::from_min_max(pos2(82.0, foot + 5.5), pos2(end, foot + 33.5))) {
            self.update_button(ui, 82.0, foot + 5.5);
        }

        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt(("threads", &project)).auto_shrink(false).show(&mut inside, |ui| {
            ui.add_space(6.0);
            if !self.search_list(ui, &project) {
                self.groups(ui, &project);
            }
            ui.add_space(8.0);
        });
    }

    /// Takes back for some seconds what went to Archive or was discarded. Gives whether it still shows.
    fn undo_button(&mut self, ui: &Ui, place: Rect) -> bool {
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
            return false;
        }
        // The last words stay until they have faded, without a click in them.
        let words = ui.data(|data| data.get_temp::<String>(last)).unwrap_or_default();
        let words = xs(tint(TEXT, share)).weight(500.0).lay(ui.painter(), &words, place.width() - 38.0);
        let keys = self.shortcuts.label("thread.undo");
        let keys = xs(tint(MUTED, share)).size(11.0, 16.0).lay(ui.painter(), &keys, 80.0);
        let bare = 28.0 + words.size().x + 10.0;
        let full = bare + 8.0 + keys.size().x;
        let has_keys = keys.size().x > 0.0 && full <= place.width();
        let rect = Rect::from_min_size(place.min, vec2(if has_keys { full } else { bare }, place.height()));

        let since = motion::mark(ui);
        let sense = if word.is_some() { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, ui.scope_id().with("undo"), sense);
        let near = motion::lit(ui, &response, response.hovered());
        theme::fill(ui.painter(), rect, 8.0, tint(TEXT, (0.07 + 0.05 * near) * share));
        icons::UNDO_2.draw(ui.painter(), pos2(rect.left() + 15.0, rect.center().y), 14.0, tint(ICON, share));
        let top = rect.center().y - 8.0;
        let after = rect.left() + 28.0 + words.size().x + 8.0;
        ui.painter().galley(pos2(rect.left() + 28.0, top), words, TEXT);
        if has_keys {
            ui.painter().galley(pos2(after, top), keys, MUTED);
        }
        motion::press(ui, &response, since);
        if let Some(word) = word {
            crate::keyboard::ring(ui.painter(), &response, 8.0);
            let (enabled, name) = (ui.is_enabled(), format!("Undo: {count} {word}"));
            response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.undo_last();
            }
        }
        true
    }

    fn groups(&mut self, ui: &mut Ui, project: &str) {
        let groups = Group::ALL.map(|group| {
            let threads: Vec<Thread> = self.shell.in_group(project, group).into_iter().cloned().collect();
            (group, threads)
        });
        if self.shell.loaded && groups.iter().all(|(_, threads)| threads.is_empty()) {
            let text = format!("No threads in {} yet", self.project_name(project));
            let text = xs(tint(MUTED, 0.6)).lay(ui.painter(), &text, 220.0);
            let at = ui.next_widget_position() + vec2(127.5 - text.size().x / 2.0, 24.0);
            ui.painter().galley(at, text, MUTED);
            return;
        }
        let time = ui.input(|input| input.time);
        let parts: Vec<Part> = groups.iter().map(|(group, threads)| self.part(ui, *group, threads)).collect();
        let (mut top, mut places, mut shelves) = (0.0, Vec::new(), String::new());
        for part in &parts {
            let mut place = |key: String, down: f32, height: f32| {
                places.push(Place { key, top: top + down, height, group: part.group });
            };
            place(part.key.clone(), 0.0, HEAD);
            for (number, thread) in part.shown.iter().enumerate() {
                place(thread.id.clone(), HEAD + part.row(number).0, ROW);
            }
            if part.hidden > 0 {
                place(format!("{} more", part.key), HEAD + part.row(part.shown.len()).0, MORE);
            }
            top += part.height() + 8.0;
            // While a group opens it moves its rows itself.
            shelves += &format!("{} ", part.open);
        }
        shelves += if self.all_done { "all" } else { "" };
        let still = crate::motion::still(ui.ctx());
        self.rows.update(places, shelves, still, time);
        self.rows.draw_leaving(ui.painter(), time);
        for part in parts {
            self.group(ui, part);
            ui.add_space(8.0);
        }
        if self.rows.moving(time) {
            ui.ctx().request_repaint();
        }
    }

    pub fn is_closed(&self, group: Group) -> bool {
        match group {
            Group::Archive => !self.stored.archive_open,
            _ => self.stored.collapsed.contains(&format!("{group:?}")),
        }
    }

    /// Whether Ctrl+Tab is at this thread now.
    fn is_marked(&self, thread: &str) -> bool {
        self.switcher.as_ref().is_some_and(|list| list.marked() == Some(thread))
    }

    /// Which rows of a group show, and how high it is.
    fn part<'a>(&self, ui: &Ui, group: Group, threads: &'a [Thread]) -> Part<'a> {
        let key = format!("{group:?}");
        let closed = self.is_closed(group);
        let open = self.open.clone().unwrap_or_default();
        let goal = if closed { 0.0 } else { 1.0 };
        let share = motion::toward(ui.ctx(), egui::Id::unique(("group opens", &key)), goal, motion::FOLD);
        let folded = share == 0.0;
        let stays = |thread: &Thread| thread.id == open || self.is_marked(&thread.id);
        let short = |place: usize, thread: &Thread| {
            let first = group != Group::Done || self.all_done || place < SHOWN_DONE;
            stays(thread) || (!folded && first)
        };
        let shown: Vec<_> =
            threads.iter().enumerate().filter(|(place, thread)| short(*place, thread)).map(|(_, it)| it).collect();
        let hidden = if group == Group::Done && !folded {
            let brief = threads.iter().enumerate().filter(|(place, it)| *place < SHOWN_DONE || stays(it)).count();
            threads.len() - brief
        } else {
            0
        };
        let selected = shown.iter().position(|thread| thread.id == open);
        // More than the list can show does not take part, or a long group would be gone at once.
        let most = if share < 1.0 { ui.clip_rect().height() } else { f32::INFINITY };
        let above = selected.unwrap_or(0) as f32 * ROW;
        let more = if hidden > 0 { MORE - 4.0 } else { 0.0 };
        let below = (shown.len() - selected.map_or(0, |kept| kept + 1)) as f32 * ROW + more;
        let (above, below) = (above.min(most), below.min(most));
        let stacked = folded && shown.iter().any(|thread| self.is_marked(&thread.id));
        Part { group, key, threads, shown, hidden, closed, open: share, selected, stacked, above, below }
    }

    fn group(&mut self, ui: &mut Ui, part: Part) {
        let (group, key, height) = (part.group, part.key.clone(), part.height());
        let open = self.open.clone().unwrap_or_default();
        let time = ui.input(|input| input.time);
        let (space, _) = ui.allocate_exact_size(vec2(255.0, height), Sense::hover());
        // The panel ends with its last row, also while that moves.
        let last = part.shown.last().map(|it| it.id.clone());
        let last = if part.hidden > 0 { Some(format!("{key} more")) } else { last };
        let down = self.rows.now(&key, time).0;
        let end = last.map_or(down, |last| self.rows.now(&last, time).0);
        let panel = Rect::from_min_size(space.min + vec2(8.0, down), vec2(239.0, (height + end - down).max(HEAD)));
        let (icon, color) = look(group);
        let painter = ui.painter().clone();
        let selected = part.selected.is_some();
        let (fill, line) = if selected { (0.18, 0.65) } else { (0.09, 0.25) };
        theme::fill(&painter, panel, 12.0, tint(color, fill));

        // Without rows the head is the whole panel.
        let bare = part.shown.is_empty();
        let head = if bare { panel } else { panel.with_max_y(panel.top() + HEAD) };
        let response = ui.interact(head, ui.scope_id().with(("group", &key)), Sense::click());
        if response.hovered() {
            // As much of the panel is around it as around the rows, on each side.
            let light = Rect::from_min_size(panel.min + vec2(5.0, 5.0), vec2(229.0, HEAD - 6.0));
            theme::fill(&painter, light, 7.0, tint(color, 0.18));
        }
        theme::outline(&painter, panel, 12.0, tint(color, line));
        crate::keyboard::ring(&painter, &response, 12.0);
        icon.draw(&painter, Icon::settled(&painter, panel.min + vec2(22.0, 20.0), 14.0), 14.0, color);
        let weight = if selected { 600.0 } else { 500.0 };
        let name = sm(TEXT).weight(weight).at(&painter, panel.min + vec2(37.0, 10.0), group.name());
        let count = part.threads.len().to_string();
        xs(tint(TEXT, 0.7)).weight(weight).at(&painter, panel.min + vec2(45.0 + name, 12.0), &count);
        let arrow = Icon::settled(&painter, panel.min + vec2(218.0, 20.0), 14.0);
        motion::chevron(&painter, arrow, 14.0, MUTED, part.open);
        let (enabled, open_now) = (ui.is_enabled(), !part.closed);
        response.widget_info(|| {
            let state = if open_now { "open" } else { "closed" };
            let name = format!("{}, {state}", group.name());
            egui::WidgetInfo::selected(egui::Role::Button, enabled, open_now, name)
        });
        let verb = if part.closed { "Expand" } else { "Collapse" };
        let hint = format!("{verb} {}", group.name());
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            self.turn_group(group);
        }

        let clip = ui.clip_rect();
        let begin = space.top() + HEAD;
        // A row that moves by itself may leave its part of the panel.
        let within = |part: &Part, top: f32, bottom: f32| {
            let moves = part.open == 1.0 || top >= bottom;
            if moves && part.open > 0.0 {
                clip
            } else {
                clip.intersect(clip.with_min_y(begin + top).with_max_y(begin + bottom))
            }
        };
        for (place, thread) in part.shown.iter().enumerate() {
            let (away, share) = self.rows.now(&thread.id, time);
            let kept = part.stacked || part.selected == Some(place);
            let (top, from, to) = part.row(place);
            let row = Rect::from_min_size(pos2(panel.left() + 5.0, begin + top + away + 1.0), vec2(229.0, 54.0));
            if self.switcher.as_mut().is_some_and(|list| list.goes_to(&thread.id)) {
                ui.scroll_to_rect(row.translate(vec2(0.0, -away)).expand(8.0), None);
            }
            ui.set_clip_rect(if kept { clip } else { within(&part, from, to) });
            if ui.clip_rect().is_positive() && ui.is_rect_visible(row) {
                self.status.drawn.thread_rows = true;
                let (since, before) = (motion::mark(ui), ui.opacity());
                ui.multiply_opacity(if kept { share } else { share * part.open });
                self.row(ui, row, thread, color, thread.id == open);
                ui.set_opacity(before);
                self.rows.keep(thread.id.clone(), motion::painted(ui, since));
            }
        }
        ui.set_clip_rect(clip);
        if part.hidden > 0 {
            let hidden = part.hidden;
            let (away, share) = self.rows.now(&format!("{key} more"), time);
            let (top, from, to) = part.row(part.shown.len());
            let share = share * part.open;
            ui.set_clip_rect(within(&part, from, to));
            let painter = ui.painter().clone();
            let more = Rect::from_min_size(pos2(panel.left() + 5.0, begin + top + 1.0 + away), vec2(229.0, 28.0));
            let response = ui.interact(more, ui.scope_id().with("more"), Sense::click());
            ui.set_clip_rect(clip);
            let hovered = response.hovered();
            if hovered {
                theme::fill(&painter, more, 8.0, tint(color, 0.18));
            }
            let text = if self.all_done { "Show less".into() } else { format!("Show {hidden} more") };
            xs(tint(if hovered { TEXT } else { MUTED }, share)).at(&painter, more.min + vec2(10.0, 6.0), &text);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.all_done = !self.all_done;
            }
        }
    }

    /// Opens or closes a group. The open thread stays as it is.
    fn turn_group(&mut self, group: Group) {
        let key = format!("{group:?}");
        if group == Group::Archive {
            self.stored.archive_open = !self.stored.archive_open;
        } else if !self.stored.collapsed.remove(&key) {
            self.stored.collapsed.insert(key);
        }
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, thread: &Thread, color: Color32, open: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("thread", &thread.id)), Sense::click());
        // Also over the small buttons in the row, which take the hover away from it. While Ctrl+Tab goes through the list
        // only its row is lit, wherever the mouse rests.
        let hovered = self.switcher.is_none() && (response.hovered() || ui.rect_contains_pointer(rect));
        let marked = self.is_marked(&thread.id);
        // The words of the open thread are on the screen.
        let draft = !open && self.has_draft(&thread.id);
        let painter = ui.painter().clone();
        if open {
            theme::fill(&painter, rect, 6.0, tint(color, 0.35));
            theme::outline(&painter, rect, 6.0, tint(color, 0.8));
        } else if hovered || marked {
            theme::fill(&painter, rect, 6.0, tint(color, 0.18));
        } else if draft {
            theme::fill(&painter, rect, 6.0, tint(theme::WARNING, 0.04));
        }
        let status = thread.status();
        let unread = thread.is_unread() && !open;
        let weight = match (open, unread) {
            (true, _) => 600.0,
            (_, true) => 500.0,
            _ => 400.0,
        };
        let archives = hovered && thread.group() != Group::Archive;
        let width = if archives {
            185.0
        } else if unread || hovered {
            195.0
        } else {
            203.0
        };
        let renames = self.rename_field(ui, rect, &thread.id);
        if !renames {
            let mut left = 10.0;
            if let Some(warning) = self.cache_warning(thread) {
                icons::CLOCK.at(&painter, rect.min + vec2(left, 12.0), 12.0, warning.color());
                left += 18.0;
            }
            let pinned = thread.pinned_at.map(|_| (icons::PIN, tint(MUTED, 0.65)));
            let unsent = draft.then_some((icons::SQUARE_PEN, theme::WARNING_TEXT));
            for (icon, color) in pinned.into_iter().chain(unsent) {
                if icon == icons::PIN {
                    let spot = Rect::from_center_size(rect.min + vec2(left + 6.0, 18.0), vec2(16.0, 16.0));
                    let spot = ui.interact(spot, ui.scope_id().with(("unpin", &thread.id)), Sense::click());
                    let hint = if open { self.with_keys("Unpin", "thread.pin") } else { "Unpin".to_owned() };
                    if spot.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
                        let command = json!({ "type": "thread.unpin", "threadId": thread.id });
                        self.command("The thread was not unpinned", command);
                    }
                }
                icon.at(&painter, rect.min + vec2(left, 12.0), 12.0, color);
                left += 18.0;
            }
            let width = if hovered && draft { width - 26.0 } else { width };
            sm(TEXT).weight(weight).within(&painter, rect.min + vec2(left, 8.0), &thread.title, width - left + 10.0);
        }
        let mut on_button = false;
        if archives && !renames {
            let place = square(rect.right() - 30.0, rect.top() + 6.0, 24.0);
            let name = "Move to Archive";
            let hint = if open { self.with_keys(name, "thread.settle") } else { name.to_owned() };
            let button = icon_control(ui, place, name, icons::ARCHIVE, 14.0, MUTED).on_hover_text(hint);
            on_button = button.hovered();
            if button.clicked() {
                self.log_command("thread.settle", None);
                self.set_settled(&thread.id, true);
            }
        }
        if hovered && draft && !renames {
            let cross = square(rect.right() - if archives { 56.0 } else { 36.0 }, rect.top() + 6.0, 24.0);
            if icon_button(ui, cross, "Discard draft", icons::X, 14.0, MUTED).clicked() {
                self.discard_draft(&thread.id);
            }
        } else if unread && !archives && !renames {
            painter.circle_filled(rect.min + vec2(215.0, 18.0), 4.0, color);
        }

        let mut x = rect.left() + 10.0;
        let line = rect.top() + 30.0;
        // What it waits for needs the whole line.
        if thread.reason().is_none() {
            let account = self.config.account_name(&thread.provider_instance_id);
            x += xs(MUTED).within(&painter, pos2(x, line), &account, 110.0) + 6.0;
            x += xs(MUTED).at(&painter, pos2(x, line), "·") + 6.0;
        }
        self.row_status(&painter, pos2(x, line), thread, status);
        if renames {
            return;
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::context_menu(&response).show(|ui| self.thread_menu(ui, &thread.id));
        // The words of the button stand where the card would be.
        if hovered && !on_button {
            self.thread_card(ui, rect, thread);
        }
        if response.clicked() {
            self.switcher = None;
            self.show_thread(&thread.id);
        }
        if response.double_clicked() {
            let text = thread.title.clone();
            self.renaming = Some(Renaming { thread: thread.id.clone(), text, started: false, tries: 0 });
        }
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
        let mut lines = vec![(None, self.project_name(&thread.project_id), tint(TEXT, 0.75))];
        if !self.config.machine.is_empty() {
            lines.push((Some(icons::SERVER), self.config.machine.clone(), tint(TEXT, 0.75)));
        }
        lines.extend(branch.map(|branch| (Some(icons::GIT_BRANCH), branch, MUTED)));
        lines.extend(thread.reason().map(|why| (Some(icons::MESSAGE_CIRCLE_QUESTION_MARK), why, theme::WARNING)));
        let model = self.model_name(choice);
        let model = model.trim_start_matches("Claude ").to_owned();
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("thread card"));
        let painter = ui.ctx().layer_painter(layer);
        let title = xs(TEXT).weight(500.0).lay(&painter, &thread.title, 312.0);
        let lay = |text: &str, color: Color32| xs(color).lay(&painter, text, 292.0);
        let lines: Vec<_> = lines.into_iter().map(|(icon, text, color)| (icon, lay(&text, color))).collect();
        let model = lay(&model, tint(TEXT, 0.75));
        let words = lines.iter().map(|(_, words)| words).chain([&model]).map(|words| words.size().x + 22.0);
        let width = words.fold(title.size().x, f32::max) + 26.0;
        let height = 43.0 + (lines.len() + 1) as f32 * 22.0;
        let most = ui.ctx().content_rect().bottom() - height - 8.0;
        let card = Rect::from_min_size(pos2(row.right() + 4.0, row.top().min(most)), vec2(width, height));
        theme::float(&painter, card, 12.0);
        painter.galley(card.min + vec2(13.0, 12.0), title, TEXT);
        let mut line = card.top() + 36.0;
        for (icon, words) in lines {
            match icon {
                Some(icon) => icon.at(&painter, pos2(card.left() + 15.0, line + 2.0), 12.0, MUTED),
                None => {
                    let mut above = ui.new_child(egui::UiBuilder::new().layer_id(layer));
                    above.set_clip_rect(card);
                    self.project_icon(&above, square(card.left() + 15.0, line + 2.0, 12.0), &thread.project_id);
                }
            }
            painter.galley(pos2(card.left() + 35.0, line), words, TEXT);
            line += 22.0;
        }
        self.provider_mark(&painter, pos2(card.left() + 21.0, line + 8.0), 12.0, &choice.instance_id, true);
        painter.galley(pos2(card.left() + 35.0, line), model, TEXT);
    }

    fn row_status(&self, painter: &egui::Painter, at: egui::Pos2, thread: &Thread, status: Status) {
        let center = at + vec2(7.0, 8.0);
        let round = |color: Color32, sign: &str| {
            painter.circle_filled(center, 6.4, color);
            let sign = xs(theme::SURFACE).size(10.0, 10.0).weight(800.0).lay(painter, sign, 20.0);
            painter.galley(center - sign.size() / 2.0, sign, theme::SURFACE);
        };
        let since = thread.activity_run_started_at.or(thread.latest_run_started_at);
        let (text, color) = match status {
            Status::Ready => {
                xs(MUTED).at(painter, at, &clock::ago(thread.active_at(), self.now));
                return;
            }
            Status::Approval => {
                icons::SHIELD_ALERT.draw(painter, center, 14.0, theme::WARNING_TEXT);
                ("Approval".to_owned(), theme::WARNING_TEXT)
            }
            Status::Input | Status::Action => {
                round(theme::WARNING, "?");
                (if status == Status::Input { "Input" } else { "Action" }.to_owned(), theme::WARNING)
            }
            Status::Request => {
                round(theme::WARNING, "?");
                ("Request".to_owned(), theme::WARNING)
            }
            Status::Failed => {
                round(theme::ERROR_TEXT, "!");
                ("Failed".to_owned(), theme::ERROR_TEXT)
            }
            Status::Limited => {
                round(theme::WARNING_TEXT, "!");
                ("Limited".to_owned(), theme::WARNING_TEXT)
            }
            Status::Stopped => {
                round(theme::WARNING, "!");
                ("Stopped".to_owned(), theme::WARNING)
            }
            Status::Asks | Status::Unfinished => {
                round(theme::WARNING, if status == Status::Asks { "?" } else { "!" });
                let why = thread.reason().unwrap_or_default();
                xs(theme::WARNING).weight(500.0).within(painter, at + vec2(18.0, 0.0), &why, 193.0);
                return;
            }
            Status::Unchecked => {
                round(theme::WARNING, "?");
                ("Not checked".to_owned(), theme::WARNING)
            }
            Status::Checking => {
                icons::CLOCK.draw(painter, center, 14.0, MUTED);
                ("Checking".to_owned(), MUTED)
            }
            Status::Waiting => {
                icons::CLOCK.draw(painter, center, 14.0, MUTED);
                ("Waiting".to_owned(), MUTED)
            }
            Status::Preparing | Status::Working => {
                icons::CIRCLE_DASHED.draw(painter, center, 14.0, theme::INFO_TEXT);
                let name = if status == Status::Working { "Working" } else { "Preparing" };
                let since = since.map(|since| format!(" {}", clock::running(since, self.now)));
                (format!("{name}{}", since.unwrap_or_default()), theme::INFO_TEXT)
            }
        };
        xs(color).weight(500.0).at(painter, at + vec2(18.0, 0.0), &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn a_new_thread_skips_an_account_that_is_nearly_used() {
        let (mut app, _wire) = crate::app::fake::window();
        let provider = |id: &str, used: u32| {
            json!({ "instanceId": id, "driver": "claudeAgent", "enabled": true, "installed": true, "auth": {},
                "usageLimits": { "windows": [{ "id": "five_hour", "usedPercent": used }] } })
        };
        app.config.providers = vec![provider("i", 97), provider("j", 10)];
        assert_eq!(app.new_model().instance_id, "i");
        let choice = |id: &str| json!({ "instanceId": id, "model": "m" });
        app.config.settings = json!({ "accountPriority": [choice("i"), choice("j")] });
        assert_eq!(app.new_model().instance_id, "j");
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

        fn click(&mut self, app: &mut App, pos: egui::Pos2, after: f64) {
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

    /// The window with this many finished threads in the first group. `a` is the open one.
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
        app.all_done = true;
        app
    }

    /// The tops of the four heads.
    fn heads(app: &App) -> Vec<f32> {
        app.rows.heads()
    }

    #[test]
    fn a_click_anywhere_on_a_head_only_opens_or_closes_the_group() {
        for group in Group::ALL {
            // Its left end, its words, the empty part, the arrow and its right end.
            for x in [10.0, 60.0, 150.0, 226.0, 245.0] {
                let mut app = with_threads(3);
                app.show_draft();
                let mut mouse = Mouse { time: 1.0 };
                mouse.draw(&mut app, 0.0, Vec::new());
                mouse.draw(&mut app, 1.0, Vec::new());
                let place = Group::ALL.iter().position(|it| *it == group).unwrap();
                let key = format!("{group:?}");
                let is_open = |app: &App| match group {
                    Group::Archive => app.stored.archive_open,
                    _ => !app.stored.collapsed.contains(&key),
                };
                let before = is_open(&app);
                let at = pos2(x, 46.0 + 42.0 + 6.0 + heads(&app)[place] + 18.0);
                mouse.click(&mut app, at, 0.5);
                assert_eq!((is_open(&app), app.open.as_deref()), (!before, None), "{group:?} at {x}");
                // The second click of a quick pair counts like the first.
                mouse.click(&mut app, at, 0.05);
                assert_eq!((is_open(&app), app.open.as_deref()), (before, None), "{group:?} at {x}");
            }
        }
    }

    #[test]
    fn a_row_under_the_mouse_has_a_button_for_the_archive() {
        for archived in [false, true] {
            let mut app = with_threads(3);
            app.show_draft();
            app.stored.archive_open = true;
            if archived {
                app.shell.threads.values_mut().for_each(|thread| thread.settled_at = Some(1));
            }
            let mut mouse = Mouse { time: 1.0 };
            mouse.draw(&mut app, 0.0, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            let head = heads(&app)[if archived { 3 } else { 0 }];
            let at = pos2(224.0, crate::app::BAR + HEADER + 6.0 + head + HEAD + 19.0);
            mouse.click(&mut app, at, 0.5);
            // In Archive there is no such button, so the click opens the thread.
            assert_eq!((app.undo.list(app.now).len(), app.open.is_some()), (usize::from(!archived), archived));
        }
    }

    #[test]
    fn a_group_opens_smoothly_and_turns_back_from_where_it_is() {
        for count in [1, 10, 100] {
            let mut app = with_threads(count);
            app.show_draft();
            let mut mouse = Mouse { time: 1.0 };
            mouse.draw(&mut app, 0.0, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            let next = |app: &App| heads(app)[1];
            let opened = next(&app);
            // With more than four there is "Show less" too.
            let less = if count > SHOWN_DONE { MORE - 4.0 } else { 0.0 };
            assert_eq!(opened, HEAD + count as f32 * ROW + less + 4.0 + 8.0);
            app.turn_group(Group::Done);
            let mut last = f32::INFINITY;
            for step in 0..6 {
                mouse.draw(&mut app, 0.012, Vec::new());
                let now = next(&app);
                assert!(now < last || (step == 1 && now <= last), "{count}: {now} after {last}");
                last = now;
            }
            assert!(last > HEAD + 12.0 && last < opened);
            // Back from the middle: the first picture is where the last one was.
            app.turn_group(Group::Done);
            mouse.draw(&mut app, 0.0, Vec::new());
            assert!((next(&app) - last).abs() < 0.5, "{count}: {} after {last}", next(&app));
            mouse.draw(&mut app, 0.02, Vec::new());
            assert!(next(&app) > last);
            mouse.draw(&mut app, 1.0, Vec::new());
            assert_eq!(next(&app), opened);
            app.turn_group(Group::Done);
            mouse.draw(&mut app, 0.01, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            assert_eq!(next(&app), HEAD + 12.0);
        }
    }

    #[test]
    fn the_row_of_the_open_thread_stays_in_a_closed_group() {
        let mut app = with_threads(10);
        let mut mouse = Mouse { time: 1.0 };
        mouse.draw(&mut app, 0.0, Vec::new());
        app.turn_group(Group::Done);
        mouse.draw(&mut app, 0.1, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        assert_eq!((heads(&app)[1], app.open.as_deref()), (HEAD + ROW + 12.0, Some("a")));
        // So does the row where Ctrl+Tab is.
        app.recent = vec!["a".into(), "t7".into()];
        app.ctx.clone().run_ui(RawInput::default(), |ui| assert!(app.switch_threads(ui, false))).textures_delta.clear();
        assert_eq!(app.switcher.as_ref().and_then(|list| list.marked()), Some("t7"));
        mouse.draw(&mut app, 0.1, vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        assert_eq!(heads(&app)[1], HEAD + 2.0 * ROW + 12.0);
        app.switcher = None;
        mouse.draw(&mut app, 0.1, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        // Its row opens it, and the head beside it does not.
        app.show_draft();
        app.stored.collapsed.clear();
        mouse.draw(&mut app, 1.0, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        mouse.click(&mut app, pos2(100.0, 46.0 + 42.0 + 6.0 + HEAD + 20.0), 0.5);
        assert!(app.open.is_some());
    }
}
