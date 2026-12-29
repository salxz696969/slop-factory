//! The list of threads, grouped by currently open project and then into the four status groups.
//! Each project group wraps its status panels and can be dragged up or down to reorder.

use crate::actions::{Done, Renaming};
use crate::app::{App, FOOTER, HEADER};
use crate::bar::{icon_button, icon_control, square};
use crate::clock;
use crate::model::{Group, ModelSelection, Status, Thread};
use crate::motion;
use crate::pages::Sheet;
use crate::rows::Place;
use crate::stored::ProjectTab;
use crate::theme::{self, ICON, Icon, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Ui, pos2, vec2};
use serde_json::json;

/// Recently done starts this short, so that the groups below stay in view.
const SHOWN_DONE: usize = 4;
const NEW_THREAD_HEIGHT: f32 = 34.0;
const HEAD: f32 = 36.0;
const ROW: f32 = 56.0;
const MORE: f32 = 34.0;
const PROJECT_HEAD: f32 = 34.0;
const PROJECT_GAP: f32 = 10.0;
const GROUP_GAP: f32 = 6.0;
const PROJECT_PAD: f32 = 6.0;
const EMPTY_HEIGHT: f32 = 34.0;
/// The rows of a group that opens or closes move at most this far.
const TRAVEL: f32 = 40.0;
/// So many seconds the mouse stays on a row before its card shows.
const CARD_WAIT: f64 = 0.5;
/// Near the top or bottom edge of the list a drag scrolls it.
const EDGE: f32 = 40.0;
/// How far a dragged project header may be pulled past the ends of the list.
const PULL: f32 = 8.0;

/// A project group in the sidebar that is being moved up or down with the mouse.
pub struct ProjectDrag {
    project: String,
    /// How far the mouse is from the top of the project header.
    grab: f32,
    /// Order before the drag, for Escape.
    before_sidebar: Vec<String>,
    before_tabs: Vec<ProjectTab>,
}

fn look(group: Group) -> (Icon, Color32) {
    match group {
        Group::Done => (icons::CHECK, theme::SUCCESS),
        Group::Input => (icons::MESSAGE_CIRCLE_QUESTION_MARK, theme::WARNING),
        Group::Working => (icons::LOADER, theme::INFO),
        Group::Archive => (icons::ARCHIVE, theme::GRAY),
    }
}

fn group_key(project: &str, group: Group) -> String {
    format!("{project}\0{group:?}")
}

/// One status group inside a project, before it is drawn.
struct Part<'a> {
    project: String,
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

/// One open project group in the sidebar, wrapping its status groups.
struct ProjectBlock<'a> {
    project: String,
    active: bool,
    closed: bool,
    open: f32,
    /// Collapsed project temporarily revealing rows while Ctrl+Tab cycles through its threads.
    stacked: Vec<&'a Thread>,
    empty: bool,
    parts: Vec<Part<'a>>,
    body: f32,
}

impl ProjectBlock<'_> {
    fn height(&self) -> f32 {
        if !self.stacked.is_empty() {
            return PROJECT_HEAD + self.stacked.len() as f32 * ROW + PROJECT_PAD;
        }
        PROJECT_HEAD + self.body * self.open
    }
}

impl App {
    /// Currently open projects shown as groups in the left sidebar, in the person's vertical order.
    pub fn sidebar_projects(&self) -> Vec<String> {
        let mut open = Vec::new();
        if let Some(laptop) = &self.laptop
            && !laptop.is_empty()
        {
            open.push(laptop.clone());
        }
        for tab in &self.stored.tabs {
            if !open.contains(&tab.project) {
                open.push(tab.project.clone());
            }
        }
        if self.stored.sidebar_order.is_empty() {
            return open;
        }
        let mut ordered = Vec::with_capacity(open.len());
        for id in &self.stored.sidebar_order {
            if open.contains(id) && !ordered.contains(id) {
                ordered.push(id.clone());
            }
        }
        for id in open {
            if !ordered.contains(&id) {
                ordered.push(id);
            }
        }
        ordered
    }

    /// Saves a new sidebar vertical order and keeps non-Home top tabs in the same relative order.
    pub fn set_sidebar_order(&mut self, order: Vec<String>) {
        self.stored.sidebar_order = order.clone();
        let laptop = self.laptop.as_deref();
        let mut next_tabs: Vec<ProjectTab> = Vec::with_capacity(self.stored.tabs.len());
        for id in order {
            if Some(id.as_str()) == laptop {
                continue;
            }
            for tab in &self.stored.tabs {
                if tab.project == id && !next_tabs.iter().any(|kept| kept.id == tab.id) {
                    next_tabs.push(tab.clone());
                }
            }
        }
        for tab in &self.stored.tabs {
            if !next_tabs.iter().any(|kept| kept.id == tab.id) {
                next_tabs.push(tab.clone());
            }
        }
        self.stored.tabs = next_tabs;
    }

    /// Updates the sidebar order when tabs are reordered in the top strip, keeping Home at its vertical slot.
    pub fn sync_sidebar_from_tabs(&mut self) {
        if self.stored.sidebar_order.is_empty() {
            return;
        }
        let laptop = self.laptop.clone();
        let mut unique_projects = Vec::new();
        for tab in &self.stored.tabs {
            if !unique_projects.contains(&tab.project) {
                unique_projects.push(tab.project.clone());
            }
        }
        let mut projects = unique_projects.into_iter();
        let mut next = Vec::new();
        for id in &self.stored.sidebar_order {
            if laptop.as_ref() == Some(id) {
                next.push(id.clone());
            } else if self.stored.has_project(id)
                && let Some(project) = projects.next()
            {
                next.push(project);
            }
        }
        next.extend(projects);
        self.stored.sidebar_order = next;
    }

    /// Escape puts a project group back that is being moved. Gives whether there was one.
    pub fn cancel_project_drag(&mut self) -> bool {
        let Some(drag) = self.project_drag.take() else { return false };
        let now = self.sidebar_projects();
        let mut restored: Vec<String> = drag.before_sidebar.into_iter().filter(|id| now.contains(id)).collect();
        for id in now {
            if !restored.contains(&id) {
                restored.push(id);
            }
        }
        self.stored.sidebar_order = restored;
        let tabs_now = std::mem::take(&mut self.stored.tabs);
        self.stored.tabs = drag
            .before_tabs
            .into_iter()
            .filter_map(|tab| tabs_now.iter().find(|cur| cur.id == tab.id).cloned())
            .collect();
        let new_tabs: Vec<ProjectTab> =
            tabs_now.into_iter().filter(|tab| !self.stored.tabs.iter().any(|kept| kept.id == tab.id)).collect();
        self.stored.tabs.extend(new_tabs);
        true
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
        let list = Rect::from_min_max(pos2(area.left(), band + NEW_THREAD_HEIGHT), pos2(area.right() - 1.0, foot));
        let shades = self.shades();
        theme::fill(ui.painter(), area, 0.0, theme::SIDEBAR);
        // Over the chat it covers what is below it, and beside it this is the same once more.
        shades.paint_band(ui.painter(), area);
        let edge = |from: f32, to: f32| Rect::from_min_max(pos2(area.right() - 1.0, from), pos2(area.right(), to));
        theme::fill(ui.painter(), edge(area.top(), band), 0.0, shades.band_line);
        theme::fill(ui.painter(), edge(band, area.bottom()), 0.0, theme::SIDEBAR.blend(tint(TEXT, 0.08)));
        let projects = self.sidebar_projects();
        if projects.is_empty() && self.project_id().is_none() {
            return;
        }

        self.search_field(ui, area, &projects);
        self.action_row(
            ui,
            Rect::from_min_size(pos2(8.0, band + 6.0), vec2(area.width() - 16.0, 28.0)),
            icons::SQUARE_PEN,
            "New thread",
            "chat.new",
            false,
        );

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
        self.update_button(ui, 82.0, foot + 5.5);
        self.undo_button(ui, Rect::from_min_max(pos2(118.0, foot + 5.5), pos2(end, foot + 33.5)));

        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("threads").auto_shrink(false).show(&mut inside, |ui| {
            ui.add_space(6.0);
            if !self.search_list(ui, &projects) {
                self.project_groups(ui, projects, list);
            }
            ui.add_space(8.0);
        });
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
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.undo_last();
            }
        }
    }

    fn project_groups(&mut self, ui: &mut Ui, mut projects: Vec<String>, list: Rect) {
        let all_threads: Vec<_> = projects
            .iter()
            .map(|project| {
                let groups = Group::ALL.map(|group| {
                    let threads: Vec<Thread> = self.shell.in_group(project, group).into_iter().cloned().collect();
                    (group, threads)
                });
                (project.clone(), groups)
            })
            .collect();
        let active_project = self.project_id().filter(|_| !self.choosing);
        let mut blocks: Vec<ProjectBlock> = all_threads
            .iter()
            .map(|(project, groups)| self.project_block(ui, project, groups, active_project.as_deref()))
            .collect();
        let origin = ui.next_widget_position();
        let dragged = self.dragged_project(ui, &mut projects, &mut blocks, origin.y, list);
        let mut starts = Vec::with_capacity(blocks.len());
        let mut total = 0.0;
        for (idx, block) in blocks.iter().enumerate() {
            starts.push(total);
            let height = if dragged.is_some_and(|(held, _)| held == idx) { PROJECT_HEAD } else { block.height() };
            total += height + PROJECT_GAP;
        }
        let total = (total - PROJECT_GAP).max(0.0);
        let (canvas, _) = ui.allocate_exact_size(vec2(255.0, total), Sense::hover());

        let time = ui.input(|input| input.time);
        let mut places = Vec::new();
        let mut shelves = String::new();
        if dragged.is_some() {
            shelves += "drag ";
        }
        if let Some(active) = &active_project {
            shelves += active;
            shelves.push(' ');
        }
        for (idx, block) in blocks.iter().enumerate() {
            shelves += &format!("{}:{} ", block.project, block.open);
            if dragged.is_some_and(|(held, _)| held == idx) || block.open == 0.0 || block.empty {
                continue;
            }
            let mut top = starts[idx] + PROJECT_HEAD;
            for part in &block.parts {
                let mut place = |key: String, down: f32, height: f32| {
                    places.push(Place { key, top: top + down, height, group: part.group });
                };
                place(part.key.clone(), 0.0, HEAD);
                for (number, thread) in part.shown.iter().enumerate() {
                    place(thread.id.clone(), HEAD + part.row(number).0, ROW);
                }
                if part.hidden > 0 {
                    place(format!("{}\0more", part.key), HEAD + part.row(part.shown.len()).0, MORE);
                }
                top += part.height() + GROUP_GAP;
                shelves += &format!("{}:{} ", part.key, part.open);
            }
            if self.all_done.contains(&block.project) {
                shelves += &format!("all:{} ", block.project);
            }
        }
        let still = motion::still(ui.ctx()) || dragged.is_some();
        self.rows.update(places, shelves, still, time);
        self.rows.draw_leaving(ui.painter(), time);

        let reorder_id = egui::Id::unique("project reorder until").with(ui.ctx().viewport_id());
        let mut reorder_until = ui.data(|data| data.get_temp::<f64>(reorder_id)).unwrap_or(0.0);
        if dragged.is_some() {
            reorder_until = time + 0.2;
            ui.data_mut(|data| data.insert_temp(reorder_id, reorder_until));
        }
        let gliding = dragged.is_some() || time < reorder_until;
        let drawn_y: Vec<f32> = blocks
            .iter()
            .enumerate()
            .map(|(idx, block)| {
                let id = egui::Id::unique(("project y", &block.project)).with(ui.ctx().viewport_id());
                match dragged {
                    Some((held, y)) if held == idx => motion::hold(ui.ctx(), id, y),
                    _ if gliding => motion::toward(ui.ctx(), id, starts[idx], motion::COLORS),
                    _ => motion::hold(ui.ctx(), id, starts[idx]),
                }
            })
            .collect();

        let can_drag = projects.len() > 1;
        let mut held_draw = None;
        for (idx, block) in blocks.into_iter().enumerate() {
            let at_y = drawn_y[idx];
            if dragged.is_some_and(|(held, _)| held == idx) {
                held_draw = Some((block, at_y));
            } else {
                self.draw_project_block(ui, canvas, block, at_y, false, can_drag, &projects);
            }
        }
        // The project group under the mouse is drawn last so it floats over the others.
        if let Some((block, at_y)) = held_draw {
            self.draw_project_block(ui, canvas, block, at_y, true, can_drag, &projects);
        }
        if self.rows.moving(time) {
            ui.ctx().request_repaint();
        }
    }

    /// Follows a vertical drag of a project group and reorders it as it passes the middle of another group.
    fn dragged_project(
        &mut self,
        ui: &Ui,
        projects: &mut Vec<String>,
        blocks: &mut Vec<ProjectBlock<'_>>,
        origin_y: f32,
        list: Rect,
    ) -> Option<(usize, f32)> {
        let drag = self.project_drag.as_ref()?;
        let current = projects.iter().position(|id| *id == drag.project);
        let (down, mouse) = ui.input(|input| (input.pointer.primary_down(), input.pointer.latest_pos()));
        let (Some(mut current), Some(mouse), true) = (current, mouse, down) else {
            self.project_drag = None;
            return None;
        };
        let others: Vec<f32> =
            blocks.iter().enumerate().filter(|(idx, _)| *idx != current).map(|(_, block)| block.height()).collect();
        let total_others: f32 = others.iter().map(|height| height + PROJECT_GAP).sum();
        let at_y = (mouse.y - drag.grab - origin_y).clamp(-PULL, total_others + PULL);
        let mut cursor = 0.0;
        let mut next = 0;
        for height in &others {
            if at_y <= cursor + height / 2.0 {
                break;
            }
            cursor += height + PROJECT_GAP;
            next += 1;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let past = if mouse.y < list.top() + EDGE {
            list.top() + EDGE - mouse.y
        } else {
            (list.bottom() - EDGE - mouse.y).min(0.0)
        };
        if past != 0.0 {
            let step = past.clamp(-EDGE, EDGE) * 14.0 * ui.input(|input| input.stable_dt.min(0.05));
            ui.scroll_with_delta_animation(vec2(0.0, step), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        if next != current {
            let moved_project = projects.remove(current);
            projects.insert(next, moved_project);
            let moved_block = blocks.remove(current);
            blocks.insert(next, moved_block);
            self.set_sidebar_order(projects.clone());
            current = next;
            ui.ctx().request_repaint();
        }
        Some((current, at_y))
    }

    fn project_block<'a>(
        &self,
        ui: &Ui,
        project: &str,
        groups: &'a [(Group, Vec<Thread>); 4],
        active_project: Option<&str>,
    ) -> ProjectBlock<'a> {
        let active = active_project == Some(project);
        let closed = self.is_project_closed(project);
        let id = egui::Id::unique(("project opens", project)).with(ui.ctx().viewport_id());
        let open = motion::toward(ui.ctx(), id, if closed { 0.0 } else { 1.0 }, motion::FOLD);
        let empty = groups.iter().all(|(_, threads)| threads.is_empty());
        let mut stacked = Vec::new();
        if open == 0.0
            && let Some(marked) = self.switcher.as_ref().and_then(crate::switcher::Switcher::marked)
            && self.shell.threads.get(marked).is_some_and(|thread| thread.project_id == project)
        {
            let open_id = self.open.as_deref();
            for (_, threads) in groups {
                for thread in threads {
                    if Some(thread.id.as_str()) == open_id || thread.id == marked {
                        stacked.push(thread);
                    }
                }
            }
        }
        let parts: Vec<Part<'a>> = if empty {
            Vec::new()
        } else {
            groups
                .iter()
                .filter(|(_, threads)| active || !threads.is_empty())
                .map(|(group, threads)| self.part(ui, project, *group, threads))
                .collect()
        };
        let body = if empty {
            if self.shell.loaded { EMPTY_HEIGHT } else { 0.0 }
        } else {
            let parts_height: f32 = parts.iter().map(Part::height).sum();
            let gaps = parts.len().saturating_sub(1) as f32 * GROUP_GAP;
            parts_height + gaps + PROJECT_PAD
        };
        ProjectBlock { project: project.to_owned(), active, closed, open, stacked, empty, parts, body }
    }

    fn project_accent(&self, project: &str) -> Option<Color32> {
        if self.is_laptop(project) {
            return None;
        }
        self.shell.project(project).map(|it| self.project_color(it))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_project_block(
        &mut self,
        ui: &mut Ui,
        canvas: Rect,
        block: ProjectBlock<'_>,
        at_y: f32,
        is_dragged: bool,
        can_drag: bool,
        projects: &[String],
    ) {
        let project = block.project.clone();
        let card_height = if is_dragged { PROJECT_HEAD } else { block.height() };
        let card = Rect::from_min_size(pos2(canvas.left() + 5.0, canvas.top() + at_y), vec2(245.0, card_height));
        if self.scroll_to_project.as_deref() == Some(project.as_str()) {
            self.scroll_to_project = None;
            let focus = card.with_max_y((card.top() + PROJECT_HEAD + 80.0).min(card.bottom()));
            ui.scroll_to_rect(focus.expand(6.0), None);
        }
        if !is_dragged && !ui.is_rect_visible(card.expand(40.0)) && self.switcher.is_none() {
            return;
        }

        let painter = ui.painter().clone();
        let accent = self.project_accent(&project);
        if is_dragged {
            painter.add(theme::SHADOW.as_shape(card, 12.0));
            theme::fill(&painter, card, 12.0, theme::POPUP);
            let (fill, line) = match accent {
                Some(color) => (tint(color, 0.16), tint(color, 0.65)),
                None => (tint(TEXT, 0.07), tint(TEXT, 0.35)),
            };
            theme::fill(&painter, card, 12.0, fill);
            theme::outline(&painter, card, 12.0, line);
        } else {
            let (fill, line) = match (accent, block.active) {
                (Some(color), true) => (tint(color, 0.10), tint(color, 0.45)),
                (Some(color), false) => (tint(color, 0.045), tint(color, 0.18)),
                (None, true) => (tint(TEXT, 0.045), tint(TEXT, 0.22)),
                (None, false) => (tint(TEXT, 0.025), tint(TEXT, 0.10)),
            };
            theme::fill(&painter, card, 12.0, fill);
            theme::outline(&painter, card, 12.0, line);
        }

        let head = card.with_max_y(card.top() + PROJECT_HEAD);
        let any_drag = self.project_drag.is_some();
        let name = self.project_name(&project);
        let waiting = self.shell.waiting(&project);
        let is_home = self.is_laptop(&project);
        let mut new_thread = false;
        let mut toggled = false;
        let mut started_drag = None;

        ui.push_id(("project_group", &project), |ui| {
            let sense = if can_drag { Sense::click_and_drag() } else { Sense::click() };
            let head_resp = ui.interact(head, ui.scope_id().with("head"), sense);
            let hovered =
                !any_drag && self.switcher.is_none() && (head_resp.hovered() || ui.rect_contains_pointer(head));
            if hovered && !is_dragged {
                let pill = Rect::from_min_size(head.min + vec2(4.0, 4.0), vec2(head.width() - 8.0, PROJECT_HEAD - 8.0));
                let light = accent.map_or(theme::HOVER, |color| tint(color, 0.16));
                theme::fill(&painter, pill, 8.0, light);
            }
            crate::keyboard::ring(&painter, &head_resp, 12.0);

            let arrow_center = Icon::settled(&painter, pos2(head.right() - 16.0, head.center().y), 14.0);
            motion::chevron(&painter, arrow_center, 14.0, MUTED, if is_dragged { 0.0 } else { block.open });

            let mut right_edge = head.right() - 28.0;
            let plus_rect = square(head.right() - 50.0, head.center().y - 11.0, 22.0);
            let mut on_plus = false;
            if hovered && !is_dragged {
                let tip = format!("New thread in {name}");
                let plus = icon_control(ui, plus_rect, &tip, icons::PLUS, 14.0, MUTED).on_hover_text(tip);
                on_plus = plus.hovered();
                if plus.clicked() {
                    new_thread = true;
                }
                right_edge = plus_rect.left() - 4.0;
            }
            if waiting > 0 {
                let count =
                    sm(theme::WARNING_TEXT).size(10.0, 10.0).weight(500.0).lay(&painter, &waiting.to_string(), 40.0);
                let badge_w = (count.size().x + 8.0).max(16.0);
                let badge = Rect::from_min_size(pos2(right_edge - badge_w, head.center().y - 8.0), vec2(badge_w, 16.0));
                theme::fill(&painter, badge, 4.0, tint(theme::WARNING, 0.16));
                painter.galley(badge.center() - count.size() / 2.0, count, theme::WARNING_TEXT);
                right_edge = badge.left() - 6.0;
            }

            let mut left_x = head.left() + 10.0;
            if can_drag {
                let grip_alpha = if is_dragged || hovered { 0.85 } else { 0.32 };
                let grip_at = Icon::settled(&painter, pos2(left_x + 2.0, head.center().y), 12.0);
                icons::GRIP_VERTICAL.draw(&painter, grip_at, 12.0, tint(MUTED, grip_alpha));
                left_x += 12.0;
            }
            self.project_icon(ui, square(left_x, head.center().y - 8.0, 16.0), &project);
            left_x += 22.0;
            let title_color = if block.active || hovered || is_dragged { TEXT } else { tint(TEXT, 0.85) };
            let weight = if block.active || is_dragged { 600.0 } else { 500.0 };
            let title_w = (right_edge - left_x).max(20.0);
            sm(title_color).weight(weight).within(&painter, pos2(left_x, head.top() + 8.0), &name, title_w);

            let (enabled, open_now) = (ui.is_enabled(), !block.closed);
            let label = name.clone();
            head_resp.widget_info(move || {
                let state = if open_now { "open" } else { "closed" };
                egui::WidgetInfo::selected(egui::Role::Button, enabled, open_now, format!("{label}, {state}"))
            });

            let press_origin = ui.input(|input| input.pointer.press_origin());
            let press_on_plus = hovered && press_origin.is_some_and(|pos| plus_rect.contains(pos));
            if can_drag
                && !press_on_plus
                && head_resp.drag_started_by(egui::PointerButton::Primary)
                && let Some(from) = press_origin
            {
                started_drag = Some(from.y - head.top());
            } else if head_resp.clicked() && !on_plus && !press_on_plus {
                toggled = true;
            }
            if is_dragged || (can_drag && head_resp.is_pointer_button_down_on() && !press_on_plus) {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if head_resp.hovered() && !on_plus {
                let cursor = if can_drag { CursorIcon::Grab } else { CursorIcon::PointingHand };
                ui.ctx().set_cursor_icon(cursor);
            }
            if !is_home
                && let Some(tab_id) =
                    self.stored.tabs.iter().find(|tab| tab.project == project).map(|tab| tab.id.clone())
            {
                let menu = egui::Popup::context_menu(&head_resp);
                menu.frame(crate::title_menu::frame()).show(|ui| self.tab_menu(ui, &tab_id));
            }
        });

        if let Some(grab) = started_drag {
            self.project_drag = Some(ProjectDrag {
                project: project.clone(),
                grab,
                before_sidebar: projects.to_vec(),
                before_tabs: self.stored.tabs.clone(),
            });
        } else if new_thread {
            self.log_command("chat.new", None);
            self.show_project_draft(&project);
        } else if toggled {
            self.turn_project(&project);
        }

        if is_dragged {
            return;
        }

        let open_thread = self.open.clone().unwrap_or_default();
        if !block.stacked.is_empty() {
            for (place, thread) in block.stacked.iter().enumerate() {
                let row = Rect::from_min_size(
                    pos2(card.left() + 9.0, head.bottom() + place as f32 * ROW + 1.0),
                    vec2(227.0, 54.0),
                );
                if self.switcher.as_mut().is_some_and(|list| list.goes_to(&thread.id)) {
                    ui.scroll_to_rect(row.expand(8.0), None);
                }
                if ui.is_rect_visible(row) {
                    self.status.drawn.thread_rows = true;
                    let color = look(thread.group()).1;
                    self.row(ui, row, thread, color, thread.id == open_thread);
                }
            }
            return;
        }

        if block.open <= 0.0 {
            return;
        }

        let outer_clip = ui.clip_rect();
        let before_opacity = ui.opacity();
        if block.open < 1.0 {
            let body_clip = Rect::from_min_max(pos2(card.left(), head.bottom()), card.max);
            ui.set_clip_rect(outer_clip.intersect(body_clip));
            ui.multiply_opacity(block.open);
        }
        ui.push_id(("project_body", &project), |ui| {
            if block.empty {
                if self.shell.loaded {
                    let place = Rect::from_min_size(pos2(card.left() + 5.0, head.bottom()), vec2(235.0, EMPTY_HEIGHT));
                    let resp = ui.interact(place, ui.scope_id().with("empty"), Sense::click());
                    let text = if block.active { format!("No threads in {name} yet") } else { "No threads yet".into() };
                    let color = if resp.hovered() { MUTED } else { tint(MUTED, 0.6) };
                    let galley = xs(color).lay(ui.painter(), &text, 220.0);
                    ui.painter().galley(place.center() - galley.size() / 2.0, galley, color);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.show_project_draft(&project);
                    }
                }
            } else {
                let mut group_y = head.bottom();
                for part in block.parts {
                    let height = part.height();
                    self.group_at(ui, pos2(card.left() + 5.0, group_y), 235.0, part);
                    group_y += height + GROUP_GAP;
                }
            }
        });
        ui.set_opacity(before_opacity);
        ui.set_clip_rect(outer_clip);
    }

    pub fn is_group_closed(&self, project: &str, group: Group) -> bool {
        match group {
            Group::Archive => !self.stored.open_archives.contains(project),
            _ => {
                let legacy = format!("{group:?}");
                self.stored.collapsed.contains(&group_key(project, group)) || self.stored.collapsed.contains(&legacy)
            }
        }
    }

    pub fn is_project_closed(&self, project: &str) -> bool {
        self.stored.collapsed_projects.contains(project)
    }

    /// Whether Ctrl+Tab is at this thread now.
    fn is_marked(&self, thread: &str) -> bool {
        self.switcher.as_ref().is_some_and(|list| list.marked() == Some(thread))
    }

    /// Which rows of a status group show, and how high it is.
    fn part<'a>(&self, ui: &Ui, project: &str, group: Group, threads: &'a [Thread]) -> Part<'a> {
        let key = group_key(project, group);
        let closed = self.is_group_closed(project, group);
        let goal = if closed { 0.0 } else { 1.0 };
        let share = motion::toward(ui.ctx(), egui::Id::unique(("group opens", &key)), goal, motion::FOLD);
        let folded = share == 0.0;
        let all_done = self.all_done.contains(project);
        let stays = |thread: &Thread| self.is_thread_in_main(&thread.id) || self.is_marked(&thread.id);
        let short = |place: usize, thread: &Thread| {
            let first = group != Group::Done || all_done || place < SHOWN_DONE;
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
        let selected = shown
            .iter()
            .position(|thread| self.focused_thread() == Some(thread.id.as_str()))
            .or_else(|| shown.iter().position(|thread| self.is_thread_in_main(&thread.id)));
        // More than the list can show does not take part, or a long group would be gone at once.
        let most = if share < 1.0 { ui.clip_rect().height() } else { f32::INFINITY };
        let above = selected.unwrap_or(0) as f32 * ROW;
        let more = if hidden > 0 { MORE - 4.0 } else { 0.0 };
        let below = (shown.len() - selected.map_or(0, |kept| kept + 1)) as f32 * ROW + more;
        let (above, below) = (above.min(most), below.min(most));
        let stacked = folded && shown.iter().any(|thread| self.is_marked(&thread.id));
        Part {
            project: project.to_owned(),
            group,
            key,
            threads,
            shown,
            hidden,
            closed,
            open: share,
            selected,
            stacked,
            above,
            below,
        }
    }

    fn group_at(&mut self, ui: &mut Ui, at: Pos2, width: f32, part: Part) {
        let (project, group, key, height) = (part.project.clone(), part.group, part.key.clone(), part.height());
        let time = ui.input(|input| input.time);
        // The panel ends with its last row, also while that moves.
        let last = part.shown.last().map(|it| it.id.clone());
        let last = if part.hidden > 0 { Some(format!("{key}\0more")) } else { last };
        let down = self.rows.now(&key, time).0;
        let end = last.map_or(down, |last| self.rows.now(&last, time).0);
        let panel = Rect::from_min_size(at + vec2(0.0, down), vec2(width, (height + end - down).max(HEAD)));
        let (icon, color) = look(group);
        let painter = ui.painter().clone();
        let selected = part.selected.is_some();
        let (fill, line) = if selected { (0.18, 0.65) } else { (0.09, 0.25) };
        theme::fill(&painter, panel, 10.0, tint(color, fill));

        // Without rows the head is the whole panel.
        let bare = part.shown.is_empty();
        let head = if bare { panel } else { panel.with_max_y(panel.top() + HEAD) };
        let response = ui.interact(head, ui.scope_id().with(("group", &key)), Sense::click());
        if self.project_drag.is_none() && response.hovered() {
            // As much of the panel is around it as around the rows, on each side.
            let light = Rect::from_min_size(panel.min + vec2(4.0, 5.0), vec2(width - 8.0, HEAD - 6.0));
            theme::fill(&painter, light, 7.0, tint(color, 0.18));
        }
        theme::outline(&painter, panel, 10.0, tint(color, line));
        crate::keyboard::ring(&painter, &response, 10.0);
        icon.draw(&painter, Icon::settled(&painter, panel.min + vec2(20.0, 20.0), 14.0), 14.0, color);
        let weight = if selected { 600.0 } else { 500.0 };
        let name = sm(TEXT).weight(weight).at(&painter, panel.min + vec2(35.0, 10.0), group.name());
        let count = part.threads.len().to_string();
        let count_width = xs(tint(TEXT, 0.7)).weight(weight).at(&painter, panel.min + vec2(43.0 + name, 12.0), &count);
        let group_keys = (!part.threads.is_empty() && self.project_id().as_deref() == Some(project.as_str()))
            .then(|| {
                crate::commands::FIRST
                    .iter()
                    .find(|(_, g)| *g == group)
                    .map(|(command, _)| self.shortcuts.label(command))
                    .filter(|keys| !keys.is_empty())
            })
            .flatten();
        if (response.hovered() || self.reveals_keys())
            && let Some(keys) = group_keys.as_deref()
        {
            crate::bar::keys(
                &painter,
                panel.right() - 36.0,
                panel.top() + 20.0,
                width - name - count_width - 84.0,
                keys,
                true,
            );
        }
        let arrow = Icon::settled(&painter, pos2(panel.right() - 21.0, panel.top() + 20.0), 14.0);
        motion::chevron(&painter, arrow, 14.0, MUTED, part.open);
        let (enabled, open_now) = (ui.is_enabled(), !part.closed);
        response.widget_info(|| {
            let state = if open_now { "open" } else { "closed" };
            let name = format!("{}, {state}", group.name());
            egui::WidgetInfo::selected(egui::Role::Button, enabled, open_now, name)
        });
        let verb = if part.closed { "Expand" } else { "Collapse" };
        let hint = match group_keys {
            Some(keys) => format!("{verb} {}\n{keys} opens its first thread", group.name()),
            None => format!("{verb} {}", group.name()),
        };
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            self.turn_group(&project, group);
        }

        let clip = ui.clip_rect();
        let begin = at.y + HEAD;
        // A row that moves by itself may leave its part of the panel.
        let within = |part: &Part, top: f32, bottom: f32| {
            let moves = part.open == 1.0 || top >= bottom;
            if moves && part.open > 0.0 {
                clip
            } else {
                clip.intersect(clip.with_min_y(begin + top).with_max_y(begin + bottom))
            }
        };
        let row_width = width - 8.0;
        for (place, thread) in part.shown.iter().enumerate() {
            let (away, share) = self.rows.now(&thread.id, time);
            let kept = part.stacked || part.selected == Some(place);
            let (top, from, to) = part.row(place);
            let row = Rect::from_min_size(pos2(panel.left() + 4.0, begin + top + away + 1.0), vec2(row_width, 54.0));
            if self.switcher.as_mut().is_some_and(|list| list.goes_to(&thread.id)) {
                ui.scroll_to_rect(row.translate(vec2(0.0, -away)).expand(8.0), None);
            }
            ui.set_clip_rect(if kept { clip } else { within(&part, from, to) });
            if ui.clip_rect().is_positive() && ui.is_rect_visible(row) {
                self.status.drawn.thread_rows = true;
                let (since, before) = (motion::mark(ui), ui.opacity());
                ui.multiply_opacity(if kept { share } else { share * part.open });
                self.row(ui, row, thread, color, self.is_thread_in_main(&thread.id));
                ui.set_opacity(before);
                self.rows.keep(thread.id.clone(), motion::painted(ui, since));
            }
        }
        ui.set_clip_rect(clip);
        if part.hidden > 0 {
            let hidden = part.hidden;
            let (away, share) = self.rows.now(&format!("{key}\0more"), time);
            let (top, from, to) = part.row(part.shown.len());
            let share = share * part.open;
            ui.set_clip_rect(within(&part, from, to));
            let painter = ui.painter().clone();
            let more = Rect::from_min_size(pos2(panel.left() + 4.0, begin + top + 1.0 + away), vec2(row_width, 28.0));
            let response = ui.interact(more, ui.scope_id().with(("more", &key)), Sense::click());
            ui.set_clip_rect(clip);
            let hovered = self.project_drag.is_none() && response.hovered();
            if hovered {
                theme::fill(&painter, more, 8.0, tint(color, 0.18));
            }
            let all_done = self.all_done.contains(&project);
            let text = if all_done { "Show less".into() } else { format!("Show {hidden} more") };
            xs(tint(if hovered { TEXT } else { MUTED }, share)).at(&painter, more.min + vec2(10.0, 6.0), &text);
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !self.all_done.remove(&project) {
                self.all_done.insert(project);
            }
        }
    }

    /// Opens or closes a status group for one project. The open thread stays as it is.
    fn turn_group(&mut self, project: &str, group: Group) {
        if group == Group::Archive {
            if !self.stored.open_archives.remove(project) {
                self.stored.open_archives.insert(project.to_owned());
            }
            return;
        }
        let legacy = format!("{group:?}");
        if self.stored.collapsed.remove(&legacy) {
            for other in self.sidebar_projects() {
                if other != project {
                    self.stored.collapsed.insert(group_key(&other, group));
                }
            }
            return;
        }
        let key = group_key(project, group);
        if !self.stored.collapsed.remove(&key) {
            self.stored.collapsed.insert(key);
        }
    }

    /// Opens or closes a project group in the sidebar.
    fn turn_project(&mut self, project: &str) {
        if !self.stored.collapsed_projects.remove(project) {
            self.stored.collapsed_projects.insert(project.to_owned());
        }
    }

    /// Switches to this project and opens a new draft thread in it.
    fn show_project_draft(&mut self, project: &str) {
        if self.is_laptop(project) {
            self.stored.active = None;
        } else {
            let tab_id = if self.stored.active_project() == Some(project) {
                self.stored.active.clone()
            } else if let Some(existing) =
                self.stored.tabs.iter().find(|tab| tab.project == project).map(|tab| tab.id.clone())
            {
                Some(existing)
            } else {
                let id = self.next_tab_id(project);
                self.stored.tabs.push(ProjectTab::with_id(id.clone(), project, None));
                Some(id)
            };
            self.stored.used.insert(project.to_owned(), self.now);
            self.stored.active = tab_id;
        }
        self.choosing = false;
        self.show_draft();
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, thread: &Thread, color: Color32, open: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("thread", &thread.id)), Sense::click_and_drag());
        // Also over the small buttons in the row, which take the hover away from it. While Ctrl+Tab goes through the list
        // only its row is lit, wherever the mouse rests.
        let hovered = self.switcher.is_none()
            && self.project_drag.is_none()
            && self.thread_drag.is_none()
            && (response.hovered() || ui.rect_contains_pointer(rect));
        let marked = self.is_marked(&thread.id);
        let focused = open && self.focused_thread() == Some(thread.id.as_str());
        // The words of the open thread are on the screen.
        let draft = !open && self.has_draft(&thread.id);
        let painter = ui.painter().clone();
        if focused {
            theme::fill(&painter, rect, 6.0, tint(color, 0.35));
            theme::outline(&painter, rect, 6.0, tint(color, 0.8));
        } else if open {
            theme::fill(&painter, rect, 6.0, tint(color, 0.24));
            theme::outline(&painter, rect, 6.0, tint(color, 0.5));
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
            rect.width() - 44.0
        } else if unread || hovered {
            rect.width() - 34.0
        } else {
            rect.width() - 26.0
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
                    if spot.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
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
        if open && self.reveals_keys() && !renames {
            crate::bar::key_tag(
                ui,
                pos2(rect.right() - 8.0, rect.bottom() - 2.0),
                1.0,
                &self.shortcuts.label("thread.settle"),
            );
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
            painter.circle_filled(pos2(rect.right() - 14.0, rect.top() + 18.0), 4.0, color);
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
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        egui::Popup::context_menu(&response).show(|ui| self.thread_menu(ui, &thread.id));
        // The words of the button stand where the card would be.
        if hovered && !on_button {
            self.thread_card(ui, rect, thread);
        }
        if response.dragged_by(egui::PointerButton::Primary) && self.thread_drag.is_none() && !on_button {
            let moved = ui.input(|input| {
                input
                    .pointer
                    .press_origin()
                    .zip(input.pointer.interact_pos())
                    .is_some_and(|(from, to)| from.distance(to) > 6.0)
            });
            if moved {
                self.thread_drag = Some(crate::multi::ThreadDrag {
                    thread_id: thread.id.clone(),
                    title: thread.title.clone(),
                    project_id: thread.project_id.clone(),
                });
            }
        }
        if response.clicked() {
            self.switcher = None;
            if self.is_multi_chat() {
                self.select_thread_in_multi(&thread.id);
            } else {
                self.go_to_thread(&thread.id);
            }
            self.scroll_to_project = None;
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

    fn row_status(&self, painter: &egui::Painter, at: Pos2, thread: &Thread, status: Status) {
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
pub fn first_thread_y() -> f32 {
    crate::app::BAR + HEADER + NEW_THREAD_HEIGHT + 6.0 + PROJECT_HEAD + HEAD + ROW / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;
    use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};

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

    /// The window with this many finished threads in the first group of project `p`. `a` is the open one.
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
        app.all_done.insert("p".into());
        app
    }

    /// The tops of the four status heads of project `p`.
    fn heads(app: &App) -> Vec<f32> {
        app.rows.heads_of("p")
    }

    fn list_top() -> f32 {
        crate::app::BAR + HEADER + NEW_THREAD_HEIGHT + 6.0
    }

    #[test]
    fn a_click_anywhere_on_a_head_only_opens_or_closes_the_group() {
        for group in Group::ALL {
            // Its left end, its words, the empty part, the arrow and its right end.
            for x in [12.0, 60.0, 150.0, 226.0, 243.0] {
                let mut app = with_threads(3);
                app.show_draft();
                let mut mouse = Mouse { time: 1.0 };
                mouse.draw(&mut app, 0.0, Vec::new());
                mouse.draw(&mut app, 1.0, Vec::new());
                let place = Group::ALL.iter().position(|it| *it == group).unwrap();
                let is_open = |app: &App| !app.is_group_closed("p", group);
                let before = is_open(&app);
                let at = pos2(x, list_top() + heads(&app)[place] + 18.0);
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
            app.stored.open_archives.insert("p".into());
            if archived {
                app.shell.threads.values_mut().for_each(|thread| thread.settled_at = Some(1));
            }
            let mut mouse = Mouse { time: 1.0 };
            mouse.draw(&mut app, 0.0, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            let head = heads(&app)[if archived { 3 } else { 0 }];
            let at = pos2(224.0, list_top() + head + HEAD + 19.0);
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
            assert_eq!(opened, PROJECT_HEAD + HEAD + count as f32 * ROW + less + 4.0 + GROUP_GAP);
            app.turn_group("p", Group::Done);
            let mut last = f32::INFINITY;
            for step in 0..6 {
                mouse.draw(&mut app, 0.012, Vec::new());
                let now = next(&app);
                assert!(now < last || (step == 1 && now <= last), "{count}: {now} after {last}");
                last = now;
            }
            assert!(last > PROJECT_HEAD + HEAD + 10.0 && last < opened);
            // Back from the middle: the first picture is where the last one was.
            app.turn_group("p", Group::Done);
            mouse.draw(&mut app, 0.0, Vec::new());
            assert!((next(&app) - last).abs() < 0.5, "{count}: {} after {last}", next(&app));
            mouse.draw(&mut app, 0.02, Vec::new());
            assert!(next(&app) > last);
            mouse.draw(&mut app, 1.0, Vec::new());
            assert_eq!(next(&app), opened);
            app.turn_group("p", Group::Done);
            mouse.draw(&mut app, 0.01, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            assert_eq!(next(&app), PROJECT_HEAD + HEAD + 4.0 + GROUP_GAP);
        }
    }

    #[test]
    fn the_row_of_the_open_thread_stays_in_a_closed_group() {
        let mut app = with_threads(10);
        let mut mouse = Mouse { time: 1.0 };
        mouse.draw(&mut app, 0.0, Vec::new());
        app.turn_group("p", Group::Done);
        mouse.draw(&mut app, 0.1, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        assert_eq!((heads(&app)[1], app.open.as_deref()), (PROJECT_HEAD + HEAD + ROW + 4.0 + GROUP_GAP, Some("a")));
        // So does the row where Ctrl+Tab is.
        app.recent = vec!["a".into(), "t7".into()];
        app.ctx.clone().run_ui(RawInput::default(), |ui| assert!(app.switch_threads(ui, false))).textures_delta.clear();
        assert_eq!(app.switcher.as_ref().and_then(|list| list.marked()), Some("t7"));
        mouse.draw(&mut app, 0.1, vec![Event::ModifiersChanged(Modifiers::CTRL)]);
        assert_eq!(heads(&app)[1], PROJECT_HEAD + HEAD + 2.0 * ROW + 4.0 + GROUP_GAP);
        app.switcher = None;
        mouse.draw(&mut app, 0.1, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        // Its row opens it, and the head beside it does not.
        app.show_draft();
        app.stored.collapsed.clear();
        mouse.draw(&mut app, 1.0, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        mouse.click(&mut app, pos2(100.0, first_thread_y()), 0.5);
        assert!(app.open.is_some());
    }

    #[test]
    fn clicking_a_thread_in_another_open_project_switches_the_project_tab() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        app.shell.loaded = true;
        assert_eq!((app.stored.active.as_deref(), app.open.as_deref()), (Some("p"), Some("a")));
        let mut mouse = Mouse { time: 1.0 };
        mouse.draw(&mut app, 0.0, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        let q_head = app.rows.heads_of("q")[0];
        mouse.click(&mut app, pos2(100.0, list_top() + q_head + HEAD + 20.0), 0.5);
        assert_eq!((app.stored.active.as_deref(), app.open.as_deref()), (Some("q"), Some("c")));
    }

    #[test]
    fn clicking_a_project_header_collapses_and_expands_its_group() {
        let mut app = with_threads(2);
        let mut mouse = Mouse { time: 1.0 };
        mouse.draw(&mut app, 0.0, Vec::new());
        mouse.draw(&mut app, 1.0, Vec::new());
        assert!(!app.is_project_closed("p"));
        mouse.click(&mut app, pos2(100.0, list_top() + PROJECT_HEAD / 2.0), 0.5);
        assert!(app.is_project_closed("p"));
        mouse.click(&mut app, pos2(100.0, list_top() + PROJECT_HEAD / 2.0), 0.5);
        assert!(!app.is_project_closed("p"));
    }

    #[test]
    fn project_groups_can_be_dragged_to_top_and_bottom_and_escape_cancels() {
        let press = |pos: Pos2, pressed: bool| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ]
        };
        for escapes in [false, true] {
            let (mut app, _wire) = crate::app::fake::window();
            crate::theme::install(&app.ctx);
            let first = app.shell.projects[0].clone();
            app.shell.projects.push(Project { id: "r".into(), title: "r".into(), ..first });
            app.stored.tabs = vec![ProjectTab::of("p"), ProjectTab::of("q"), ProjectTab::of("r")];
            app.stored.collapsed_projects.extend(["p".into(), "q".into(), "r".into()]);
            app.shell.loaded = true;
            let mut mouse = Mouse { time: 1.0 };
            mouse.draw(&mut app, 0.0, Vec::new());
            mouse.draw(&mut app, 1.0, Vec::new());
            let from = pos2(100.0, list_top() + PROJECT_HEAD / 2.0);
            mouse.draw(&mut app, 0.1, press(from, true));
            // Drag first group all the way to the bottom.
            let step = PROJECT_HEAD + PROJECT_GAP;
            mouse.draw(&mut app, 0.1, vec![Event::PointerMoved(pos2(100.0, from.y + 12.0))]);
            mouse.draw(&mut app, 0.1, vec![Event::PointerMoved(pos2(100.0, from.y + 2.0 * step + 10.0))]);
            mouse.draw(&mut app, 0.1, vec![Event::PointerMoved(pos2(100.0, from.y + 2.0 * step + 12.0))]);
            assert_eq!(app.sidebar_projects(), ["q", "r", "p"]);
            assert_eq!(app.stored.tab_projects(), ["q", "r", "p"]);
            // Drag it back up to the middle.
            mouse.draw(&mut app, 0.1, vec![Event::PointerMoved(pos2(100.0, from.y + step))]);
            mouse.draw(&mut app, 0.1, vec![Event::PointerMoved(pos2(100.0, from.y + step))]);
            assert_eq!(app.sidebar_projects(), ["q", "p", "r"]);
            if escapes {
                let key = Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                mouse.draw(&mut app, 0.1, vec![key]);
            }
            mouse.draw(&mut app, 0.1, press(pos2(100.0, from.y + step), false));
            mouse.draw(&mut app, 0.1, Vec::new());
            let wanted = if escapes { ["p", "q", "r"] } else { ["q", "p", "r"] };
            assert_eq!(app.sidebar_projects(), wanted);
            assert_eq!(app.stored.tab_projects(), wanted);
            assert!(app.project_drag.is_none());
        }
    }

    #[test]
    fn home_can_be_dragged_in_sidebar_while_tabs_stay_synced() {
        let (mut app, _wire) = crate::app::fake::window();
        app.laptop = Some("home".into());
        assert_eq!(app.sidebar_projects(), ["home", "p", "q"]);
        app.set_sidebar_order(vec!["q".into(), "home".into(), "p".into()]);
        assert_eq!(app.sidebar_projects(), ["q", "home", "p"]);
        assert_eq!(app.stored.tab_projects(), ["q", "p"]);
        // Reordering top tabs keeps Home at its vertical slot in the sidebar.
        app.stored.tabs = vec![ProjectTab::of("p"), ProjectTab::of("q")];
        app.sync_sidebar_from_tabs();
        assert_eq!(app.sidebar_projects(), ["p", "home", "q"]);
    }
}
