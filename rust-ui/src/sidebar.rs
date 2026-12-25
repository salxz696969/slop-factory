//! The list of threads in its four groups. Each group is a panel in its own color.

use crate::actions::{Done, Renaming};
use crate::app::App;
use crate::bar::{icon_button, square, turning_button};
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
    /// The open thread is in it.
    selected: bool,
    height: f32,
}

impl Part<'_> {
    fn rows(&self) -> f32 {
        self.shown.len() as f32 * ROW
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
        let latest = || latest().map(|thread| thread.model_selection.clone()).filter(|choice| self.is_usable(choice));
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
        theme::fill(ui.painter(), area, 0.0, theme::SIDEBAR);
        let edge = Rect::from_min_max(pos2(area.right() - 1.0, area.top()), area.max);
        ui.painter().rect_filled(edge, 0.0, tint(TEXT, 0.08));
        let Some(project) = self.project_id() else { return };

        let top = area.top();
        self.search_field(ui, area, &project);
        self.project_icon(ui, square(197.0, top + 16.0, 16.0), &project);
        if icon_button(ui, square(219.0, top + 10.0, 28.0), "New thread", icons::SQUARE_PEN, 16.0, ICON).clicked() {
            self.show_draft();
        }

        let foot = area.bottom() - 48.0;
        for (left, sheet, icon) in [
            (10.0, Sheet::Settings, icons::SETTINGS),
            (46.0, Sheet::Usage, icons::CHART_NO_AXES_COLUMN),
            (82.0, Sheet::Activity, icons::ACTIVITY),
        ] {
            if icon_button(ui, square(left, foot + 10.0, 28.0), sheet.name(), icon, 16.0, ICON).clicked() {
                self.open_sheet(sheet);
            }
        }
        // A release of T3 Code was reviewed. The settings lead to its page.
        let news = motion::shows(ui.ctx(), ui.scope_id().with("news"), self.has_upstream_news(), motion::NOTE);
        ui.painter().circle_filled(pos2(33.0, foot + 15.0), 3.0, tint(theme::PRIMARY, news));

        let mut end = area.right() - 9.0;
        if self.pressure_warning(ui, end, foot + 10.0) {
            end -= 32.0;
        }
        self.undo_line(ui, Rect::from_min_max(pos2(114.0, foot + 12.0), pos2(end, foot + 36.0)));

        let list = Rect::from_min_max(pos2(area.left(), top + 42.0), pos2(area.right() - 1.0, foot));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt(("threads", &project)).auto_shrink(false).show(&mut inside, |ui| {
            ui.add_space(6.0);
            if !self.search_list(ui, &project) {
                self.groups(ui, &project);
            }
            ui.add_space(8.0);
        });
    }

    /// Says for some seconds that a thread went to Archive, and how it comes back.
    fn undo_line(&mut self, ui: &mut Ui, line: Rect) {
        let done = self.undo.list(self.now);
        let share = motion::shows(ui.ctx(), ui.scope_id().with("undo words"), !done.is_empty(), motion::NOTE);
        let note = egui::Id::unique("undo words").with(ui.ctx().viewport_id());
        let Some(word) = done.first().map(Done::word) else {
            // The last words stay until they have faded, without a click in them.
            if let Some((words, undo)) = ui.data(|data| data.get_temp::<(String, String)>(note)).filter(|_| share > 0.0)
            {
                let look = |color| xs(tint(color, share)).size(11.0, 16.0);
                let undo = look(TEXT).lay(ui.painter(), &undo, line.width());
                let words = look(MUTED).lay(ui.painter(), &words, line.width());
                let at = pos2(line.right() - undo.size().x, line.top() + 4.0);
                ui.painter().galley(at - vec2(4.0 + words.size().x, 0.0), words, MUTED);
                ui.painter().galley(at, undo, TEXT);
            }
            return;
        };
        let words = match (done.len(), word) {
            (1, "done") => "Done,".to_owned(),
            (1, _) => "Discarded,".to_owned(),
            (count, "done") => format!("{count} done,"),
            (count, _) => format!("Discarded {count},"),
        };
        // It goes away without a movement of the mouse.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        let look = xs(tint(MUTED, share)).size(11.0, 16.0);
        let keys = self.shortcuts.label("thread.undo");
        let undo = if keys.is_empty() { "Undo".to_owned() } else { format!("{keys} to undo") };
        ui.data_mut(|data| data.insert_temp(note, (words.clone(), undo.clone())));
        let button = xs(tint(TEXT, share)).size(11.0, 16.0).lay(ui.painter(), &undo, line.width());
        let rect = Rect::from_min_size(pos2(line.right() - button.size().x, line.top() + 4.0), button.size());
        let words = look.lay(ui.painter(), &words, line.width());
        let at = pos2(rect.left() - 4.0 - words.size().x, rect.top());
        ui.painter().galley(at, words, MUTED);
        ui.painter().galley(rect.min, button, TEXT);
        let response = ui.interact(rect, ui.scope_id().with("undo"), Sense::click());
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.undo_last();
        }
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
        let parts: Vec<Part> = groups.iter().map(|(group, threads)| self.part(*group, threads)).collect();
        let (mut top, mut places, mut shelves) = (0.0, Vec::new(), String::new());
        for part in &parts {
            let mut place = |key: String, down: f32, height: f32| {
                places.push(Place { key, top: top + down, height, group: part.group });
            };
            place(part.key.clone(), 0.0, HEAD);
            for (number, thread) in part.shown.iter().enumerate() {
                place(thread.id.clone(), HEAD + number as f32 * ROW, ROW);
            }
            if part.hidden > 0 {
                place(format!("{} more", part.key), HEAD + part.rows(), MORE);
            }
            top += part.height + 8.0;
            shelves += if part.closed { "-" } else { "+" };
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

    /// Which rows of a group show, and how high it is.
    fn part<'a>(&self, group: Group, threads: &'a [Thread]) -> Part<'a> {
        let key = format!("{group:?}");
        let is_archive = group == Group::Archive;
        let closed = if is_archive { !self.stored.archive_open } else { self.stored.collapsed.contains(&key) };
        let open = self.open.clone().unwrap_or_default();
        let selected = threads.iter().any(|thread| thread.id == open);
        let short = |place: usize, thread: &Thread| {
            let first = group != Group::Done || self.all_done || place < SHOWN_DONE;
            thread.id == open || (!closed && first)
        };
        let shown: Vec<_> =
            threads.iter().enumerate().filter(|(place, thread)| short(*place, thread)).map(|(_, it)| it).collect();
        let hidden = if group == Group::Done && !closed {
            let brief = threads.iter().enumerate().filter(|(place, it)| *place < SHOWN_DONE || it.id == open).count();
            threads.len() - brief
        } else {
            0
        };
        let rows = shown.len() as f32 * ROW;
        let height = match (shown.is_empty(), hidden > 0) {
            (_, true) => HEAD + rows + MORE,
            (true, false) => HEAD + 4.0,
            (false, false) => HEAD + rows + 4.0,
        };
        Part { group, key, threads, shown, hidden, closed, selected, height }
    }

    fn group(&mut self, ui: &mut Ui, part: Part) {
        let rows = part.rows();
        let Part { group, key, threads, shown, hidden, closed, selected, height } = part;
        let is_archive = group == Group::Archive;
        let open = self.open.clone().unwrap_or_default();
        let time = ui.input(|input| input.time);
        let (space, _) = ui.allocate_exact_size(vec2(255.0, height), Sense::hover());
        // The panel ends with its last row, also while that moves.
        let last = if hidden > 0 { Some(format!("{key} more")) } else { shown.last().map(|it| it.id.clone()) };
        let down = self.rows.now(&key, time).0;
        let end = last.map_or(down, |last| self.rows.now(&last, time).0);
        let panel = Rect::from_min_size(space.min + vec2(8.0, down), vec2(239.0, (height + end - down).max(HEAD)));
        let (icon, color) = look(group);
        let painter = ui.painter().clone();
        let (fill, line) = if selected { (0.18, 0.65) } else { (0.09, 0.25) };
        theme::fill(&painter, panel, 12.0, tint(color, fill));
        theme::outline(&painter, panel, 12.0, tint(color, line));

        let head = Rect::from_min_size(panel.min + vec2(5.0, 3.0), vec2(229.0, 32.0));
        let response = ui.interact(head, ui.scope_id().with(("group", &key)), Sense::click());
        if response.hovered() {
            theme::fill(&painter, head, 8.0, tint(color, 0.18));
        }
        icon.at(&painter, panel.min + vec2(15.0, 12.0), 14.0, color);
        let weight = if selected { 600.0 } else { 500.0 };
        let name = sm(TEXT).weight(weight).at(&painter, panel.min + vec2(37.0, 9.0), group.name());
        let count = threads.len().to_string();
        xs(tint(TEXT, 0.7)).weight(weight).at(&painter, panel.min + vec2(45.0 + name, 11.0), &count);
        let turned = motion::toward(ui.ctx(), response.id.with("arrow"), f32::from(u8::from(!closed)), motion::COLORS);
        let arrow = square(panel.left() + 206.0, panel.top() + 7.0, 24.0);
        let arrow = turning_button(ui, arrow, &key, 14.0, MUTED, turned);
        let mut turns = arrow.clicked() != response.double_clicked();
        if response.clicked() {
            if group == Group::Archive {
                // Looking in Archive must not leave the open thread.
                turns = !turns;
            } else {
                turns |= closed;
                if !selected && let Some(first) = threads.first() {
                    self.show_thread(&first.id);
                }
            }
        }
        if turns && is_archive {
            self.stored.archive_open = closed;
        } else if turns && !self.stored.collapsed.remove(&key) {
            self.stored.collapsed.insert(key.clone());
        }

        for (place, thread) in shown.iter().enumerate() {
            let (away, share) = self.rows.now(&thread.id, time);
            let top = space.top() + HEAD + place as f32 * ROW + away;
            let row = Rect::from_min_size(pos2(panel.left() + 5.0, top + 1.0), vec2(229.0, 54.0));
            if ui.is_rect_visible(row) {
                self.status.drawn.thread_rows = true;
                let (since, before) = (motion::mark(ui), ui.opacity());
                ui.multiply_opacity(share);
                self.row(ui, row, thread, color, thread.id == open);
                ui.set_opacity(before);
                self.rows.keep(thread.id.clone(), motion::painted(ui, since));
            }
        }
        if hidden > 0 {
            let (away, share) = self.rows.now(&format!("{key} more"), time);
            let top = space.top() + HEAD + rows + 1.0 + away;
            let more = Rect::from_min_size(pos2(panel.left() + 5.0, top), vec2(229.0, 28.0));
            let response = ui.interact(more, ui.scope_id().with("more"), Sense::click());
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

    fn row(&mut self, ui: &mut Ui, rect: Rect, thread: &Thread, color: Color32, open: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("thread", &thread.id)), Sense::click());
        // Also over the small buttons in the row, which take the hover away from it.
        let hovered = response.hovered() || ui.rect_contains_pointer(rect);
        // The words of the open thread are on the screen.
        let draft = !open && self.has_draft(&thread.id);
        let painter = ui.painter().clone();
        if open {
            theme::fill(&painter, rect, 6.0, tint(color, 0.35));
            theme::outline(&painter, rect, 6.0, tint(color, 0.8));
        } else if hovered {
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
        let width = if unread || hovered { 195.0 } else { 203.0 };
        let renames = self.rename_field(ui, rect, &thread.id);
        if !renames {
            let mut left = 10.0;
            let pinned = thread.pinned_at.map(|_| (icons::PIN, tint(MUTED, 0.65)));
            let unsent = draft.then_some((icons::SQUARE_PEN, theme::WARNING_TEXT));
            for (icon, color) in pinned.into_iter().chain(unsent) {
                if icon == icons::PIN {
                    let spot = Rect::from_center_size(rect.min + vec2(left + 6.0, 18.0), vec2(16.0, 16.0));
                    let spot = ui.interact(spot, ui.scope_id().with(("unpin", &thread.id)), Sense::click());
                    if spot.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Unpin").clicked() {
                        let command = json!({ "type": "thread.unpin", "threadId": thread.id });
                        self.command("The thread was not unpinned", command);
                    }
                }
                icon.at(&painter, rect.min + vec2(left, 12.0), 12.0, color);
                left += 18.0;
            }
            let width = if hovered && draft { width - 18.0 } else { width };
            sm(TEXT).weight(weight).within(&painter, rect.min + vec2(left, 8.0), &thread.title, width - left + 10.0);
        }
        if hovered && draft && !renames {
            let cross = square(rect.right() - 36.0, rect.top() + 6.0, 24.0);
            if icon_button(ui, cross, "Discard draft", icons::X, 14.0, MUTED).clicked() {
                self.discard_draft(&thread.id);
            }
        } else if unread && !renames {
            painter.circle_filled(rect.min + vec2(215.0, 18.0), 4.0, color);
        }

        let mut x = rect.left() + 10.0;
        let line = rect.top() + 30.0;
        let account = self.config.account_name(&thread.provider_instance_id);
        x += xs(MUTED).within(&painter, pos2(x, line), &account, 110.0) + 6.0;
        x += xs(MUTED).at(&painter, pos2(x, line), "·") + 6.0;
        self.row_status(&painter, pos2(x, line), thread, status);
        if renames {
            return;
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::context_menu(&response).show(|ui| self.thread_menu(ui, &thread.id));
        if hovered {
            self.thread_card(ui, rect, thread);
        }
        if response.clicked() {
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
        theme::float(&painter, card, 6.0);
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

    #[test]
    fn a_click_on_archive_opens_the_group_and_keeps_the_thread() {
        let (mut app, _wire) = crate::app::fake::window();
        crate::theme::install(&app.ctx);
        app.shell.threads.values_mut().for_each(|thread| thread.latest_run_id = Some("r".into()));
        app.shell.threads.get_mut("b").unwrap().settled_at = Some(1);
        app.shell.loaded = true;
        let ctx = app.ctx.clone();
        let mut time = 0.0;
        let mut draw = |app: &mut App, events: Vec<Event>| {
            time += 1.0;
            let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
            let input = RawInput { screen_rect, events, time: Some(time), ..RawInput::default() };
            ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
        };
        let mut click = |app: &mut App, pos: egui::Pos2| {
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            draw(app, vec![Event::PointerMoved(pos)]);
            draw(app, vec![press(true), press(false)]);
            draw(app, Vec::new());
        };
        // Below the groups with one thread, none and none.
        let archive = pos2(100.0, 46.0 + 42.0 + 6.0 + (HEAD + ROW + 12.0) + 2.0 * (HEAD + 12.0) + 18.0);
        let closed = |app: &App| !app.stored.archive_open;
        assert!(closed(&app));
        click(&mut app, archive);
        assert_eq!((app.open.as_deref(), closed(&app)), (Some("a"), false));
        click(&mut app, archive);
        assert_eq!((app.open.as_deref(), closed(&app)), (Some("a"), true));
        // Another group opens its first thread, and itself when it was closed.
        app.show_thread("c");
        app.stored.collapsed.insert("Done".into());
        app.stored.active = Some("p".into());
        click(&mut app, pos2(100.0, 46.0 + 42.0 + 6.0 + 18.0));
        assert_eq!((app.open.as_deref(), app.stored.collapsed.contains("Done")), (Some("a"), false));
    }
}
