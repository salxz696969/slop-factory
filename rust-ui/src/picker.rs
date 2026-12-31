//! The list of models, opened from the button in the message box or with Ctrl+Shift+M: the slots of Favorites in
//! their rank, and every model of every account. A slot is one model on one account. Slot 1 is what new chats
//! start with. The rank does nothing else: chats do not move to another account by themselves.

use crate::app::App;
use crate::composer::provider_logo;
use crate::limits::{Reading, color_in_popup, groups};
use crate::mascot::Scene;
use crate::model::ModelSelection;
use crate::motion::{self, FOLD};
use crate::order::slot_at;
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, CursorIcon, Event, Id, Key, Modifiers, Painter, PointerButton, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// A line of the list.
const LINE: f32 = 40.0;
/// The title of an agent in All models.
const GROUP: f32 = 26.0;
const WIDE: f32 = 620.0;

#[derive(Default)]
pub struct Picker {
    /// The All models tab is open, and not Favorites.
    pub all: bool,
    /// The lit line.
    pub lit: usize,
    /// The lit line comes into view in the next picture.
    pub show_lit: bool,
    /// The effort that a line takes after ← or →: its account, its model and the effort.
    pub effort: Option<(String, String, String)>,
    /// Older models are shown in All models.
    pub old: bool,
    /// The slot that is dragged, and where in it the mouse took it.
    held: Option<(usize, f32)>,
}

/// A model on an account.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub instance: String,
    pub slug: String,
    pub name: String,
    pub driver: String,
    /// Its place in Favorites, from 1.
    pub slot: Option<usize>,
    pub old: bool,
}

/// What stands in the list.
enum Item {
    Group(String),
    Line(Line),
    /// The line that shows older models, and whether they are shown.
    MoreOld(bool),
}

struct Look {
    lit: bool,
    held: bool,
    all: bool,
}

/// The limits that count for a model of an account. An account with pools of models (Antigravity) has those of the
/// pool the model is in.
pub fn readings_for(provider: &Value, slug: &str, now: i64) -> Vec<Reading> {
    let mut all = groups(&provider["usageLimits"], now);
    if all.len() > 1 {
        let gemini = slug.starts_with("gemini");
        let place = all.iter().position(|group| {
            let name = group.name.as_deref().unwrap_or_default().to_ascii_lowercase();
            name.contains("gemini") == gemini
        });
        return all.swap_remove(place.unwrap_or(0)).readings;
    }
    all.pop().map(|group| group.readings).unwrap_or_default()
}

/// The favorites as the settings have them, in their rank.
pub fn favorites(settings: &Value) -> Vec<ModelSelection> {
    let all = settings["favorites"].as_array().into_iter().flatten();
    let one = |it: &Value| {
        let (instance, model) = (it["provider"].as_str()?, it["model"].as_str()?);
        Some(ModelSelection { instance_id: instance.to_owned(), model: model.to_owned(), options: None })
    };
    all.filter_map(one).collect()
}

/// The slot that a typed `1` to `9` takes.
fn digit(event: &Event) -> Option<usize> {
    let Event::Text(text) = event else { return None };
    let number = text.parse::<usize>().ok()?;
    (1..=9).contains(&number).then_some(number)
}

impl App {
    pub fn driver_of(&self, id: &str) -> Option<String> {
        self.config.provider(id)?["driver"].as_str().map(str::to_owned)
    }

    /// The providers with an account that is switched on.
    pub fn drivers_in_use(&self) -> Vec<String> {
        let mut drivers: Vec<String> = Vec::new();
        for provider in self.config.providers.iter().filter(|provider| provider["enabled"] == true) {
            let driver = provider["driver"].as_str().unwrap_or_default();
            if !drivers.iter().any(|known| known == driver) {
                drivers.push(driver.to_owned());
            }
        }
        drivers
    }

    pub fn email_of(&self, id: &str) -> Option<String> {
        let email = self.config.provider(id)?["auth"]["email"].as_str()?.trim();
        (!email.is_empty()).then(|| email.to_owned())
    }

    /// The slots of Favorites whose account is on, in their rank.
    pub fn slots(&self) -> Vec<ModelSelection> {
        let on = |one: &ModelSelection| self.config.provider(&one.instance_id).is_some_and(|it| it["enabled"] == true);
        favorites(&self.config.settings).into_iter().filter(on).collect()
    }

    /// Saves Favorites in this rank, shown at once.
    pub fn save_slots(&mut self, list: &[ModelSelection]) {
        let favorites: Vec<Value> =
            list.iter().map(|it| json!({ "provider": it.instance_id, "model": it.model })).collect();
        self.config.settings["favorites"] = json!(favorites);
        self.change_settings(json!({ "favorites": favorites }));
    }

    /// Adds a model of an account to Favorites as the last slot, or takes it out.
    pub fn set_favorite_model(&mut self, account: &str, model: &str, favorite: bool) {
        let mut list = favorites(&self.config.settings);
        let is_it = |one: &ModelSelection| one.instance_id == account && one.model == model;
        if favorite == list.iter().any(is_it) {
            return;
        }
        if favorite {
            list.push(ModelSelection { instance_id: account.to_owned(), model: model.to_owned(), options: None });
        } else {
            list.retain(|one| !is_it(one));
        }
        self.save_slots(&list);
    }

    /// Moves the slot shown at `from` to the place of the one shown at `to`.
    pub fn move_slot(&mut self, from: usize, to: usize) {
        let shown = self.slots();
        let (Some(moving), Some(target)) = (shown.get(from).cloned(), shown.get(to).cloned()) else { return };
        let mut list = favorites(&self.config.settings);
        list.retain(|one| *one != moving);
        let at = list.iter().position(|one| *one == target).map_or(list.len(), |at| at + usize::from(to > from));
        list.insert(at, moving);
        self.save_slots(&list);
    }

    fn line_of(&self, provider: &Value, model: &Value, slots: &[ModelSelection]) -> Line {
        let instance = provider["instanceId"].as_str().unwrap_or_default().to_owned();
        let slug = model["slug"].as_str().unwrap_or_default().to_owned();
        let slot = slots.iter().position(|one| one.instance_id == instance && one.model == slug).map(|at| at + 1);
        Line {
            name: model["name"].as_str().unwrap_or(&slug).to_owned(),
            driver: provider["driver"].as_str().unwrap_or_default().to_owned(),
            old: model["isLegacy"] == true,
            instance,
            slug,
            slot,
        }
    }

    /// The lines of Favorites. A slot whose model the account no longer lists stays, so it can be taken out.
    pub fn favorite_lines(&self) -> Vec<Line> {
        let slots = self.slots();
        let line = |(place, one): (usize, &ModelSelection)| {
            let provider = self.config.provider(&one.instance_id).cloned().unwrap_or_default();
            let known = self.model_entry(one).cloned().unwrap_or_else(|| json!({ "slug": one.model }));
            Line { slot: Some(place + 1), slug: one.model.clone(), ..self.line_of(&provider, &known, &slots) }
        };
        slots.iter().enumerate().map(line).collect()
    }

    /// Every model of every account that is on, by agent, that fits the words. Older models only with `old`, when
    /// they are a slot, or when they are the chosen one.
    pub fn all_lines(&self, wanted: &str, old: bool, now: &ModelSelection) -> Vec<Line> {
        let slots = self.slots();
        let now_slug = self.canonical_model(now);
        let mut lines = Vec::new();
        for driver in self.drivers_in_use() {
            let on = |it: &&Value| it["enabled"] == true && it["driver"] == driver.as_str();
            for provider in self.config.providers.iter().filter(on) {
                for model in provider["models"].as_array().into_iter().flatten() {
                    let line = self.line_of(provider, model, &slots);
                    let chosen = line.instance == now.instance_id && line.slug == now_slug;
                    if !chosen && self.is_hidden_model(&line.instance, &line.slug) {
                        continue;
                    }
                    let fits = if wanted.is_empty() {
                        !line.old || old || line.slot.is_some() || chosen
                    } else {
                        let email = self.email_of(&line.instance).unwrap_or_default().to_lowercase();
                        let words = format!("{} {} {email}", line.name.to_lowercase(), line.slug);
                        wanted.split_whitespace().all(|word| words.contains(word))
                    };
                    if fits {
                        lines.push(line);
                    }
                }
            }
        }
        lines
    }

    /// The choice that a line makes from the one there is now, with the effort chosen for it.
    fn choice_of(&self, line: &Line, now: &ModelSelection) -> ModelSelection {
        let options = self.options_for(now, &line.instance, &line.slug);
        let mut choice = ModelSelection { instance_id: line.instance.clone(), model: line.slug.clone(), options };
        if let Some((instance, slug, effort)) = &self.composer.picker.effort
            && *instance == line.instance
            && *slug == line.slug
            && let Some(option) = self.choices(&choice).first().map(|it| (*it).clone())
        {
            let mut options = choice.options.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
            options.retain(|one| one["id"] != option["id"]);
            options.push(json!({ "id": option["id"], "value": effort }));
            choice.options = Some(options.into());
        }
        choice
    }

    /// Takes the next or the previous effort for a line, or with `round` the first after the last.
    fn step_line_effort(&mut self, line: &Line, now: &ModelSelection, up: bool, round: bool) {
        let choice = self.choice_of(line, now);
        let Some(option) = self.choices(&choice).first().map(|it| (*it).clone()) else { return };
        let words = option["promptInjectedValues"].as_array().cloned().unwrap_or_default();
        let values = option["options"].as_array().into_iter().flatten().filter(|value| !words.contains(&value["id"]));
        let values: Vec<String> = values.filter_map(|value| value["id"].as_str().map(str::to_owned)).collect();
        if values.is_empty() {
            return;
        }
        let chosen = Self::chosen_option(&choice, &option);
        let place = values.iter().position(|value| Some(value) == chosen.as_ref()).unwrap_or(0);
        let last = values.len() - 1;
        let next = match (up, round) {
            (true, true) if place == last => 0,
            (true, _) => (place + 1).min(last),
            (false, _) => place.saturating_sub(1),
        };
        self.composer.picker.effort = Some((line.instance.clone(), line.slug.clone(), values[next].clone()));
    }

    fn is_line_chosen(&self, line: &Line, now: &ModelSelection) -> bool {
        line.instance == now.instance_id && line.slug == self.canonical_model(now)
    }

    /// The list of models in its popup.
    pub fn model_picker(&mut self, ui: &mut Ui, now: &ModelSelection) {
        let search_id = crate::keyboard::field_id(ui, "models");
        if ui.ctx().read_response(search_id).is_none() {
            self.composer.search.clear();
            // Without favorites there is only All models to choose from. The chosen line is lit.
            let all = self.slots().is_empty();
            let shown = if all { self.all_lines("", false, now) } else { self.favorite_lines() };
            let lit = shown.iter().position(|line| self.is_line_chosen(line, now));
            self.composer.picker = Picker { all, lit: lit.unwrap_or(0), show_lit: true, ..Default::default() };
            self.read_limits(false);
        }
        let wanted = self.composer.search.trim().to_lowercase();
        // Words look in all models.
        let all = self.composer.picker.all || !wanted.is_empty();
        let lines = if all { self.all_lines(&wanted, self.composer.picker.old, now) } else { self.favorite_lines() };
        let has_old =
            all && wanted.is_empty() && self.all_lines("", true, now).len() > self.all_lines("", false, now).len();
        let count = lines.len() + usize::from(has_old);
        self.composer.picker.lit = self.composer.picker.lit.min(count.saturating_sub(1));
        let mut take = self.picker_keys(ui, search_id, &lines, count, all, wanted.is_empty(), now);
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            ui.close();
            return;
        }

        let window = ui.ctx().content_rect().size() - vec2(24.0, 28.0);
        let groups = if all {
            lines.iter().map(|line| &line.driver).collect::<std::collections::BTreeSet<_>>().len()
        } else {
            0
        };
        let rows = groups as f32 * GROUP + count.max(1) as f32 * LINE;
        let tall = (104.0 + rows + 52.0).min(window.y.min(600.0)).max(240.0);
        let (area, _) = ui.allocate_exact_size(vec2(WIDE.min(window.x), tall), Sense::hover());
        let painter = ui.painter().clone();
        let foot = area.bottom() - 46.0;
        let stroke = egui::Stroke::new(1.0, theme::border());

        // The field to search in.
        let field = Rect::from_min_size(area.min + vec2(12.0, 12.0), vec2(area.width() - 24.0, 34.0));
        theme::fill(&painter, field, 8.0, theme::popup_field());
        icons::SEARCH.draw(&painter, pos2(field.left() + 17.0, field.center().y), 15.0, tint(theme::muted(), 0.8));
        let text = Rect::from_min_max(field.min + vec2(34.0, 8.0), field.max - vec2(10.0, 6.0));
        let edit = egui::TextEdit::singleline(&mut self.composer.search).frame(egui::Frame::NONE);
        let edit = edit.id(search_id).margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id);
        let edit = ui.put(text, edit);
        if ui.memory(|memory| memory.focused().is_none()) && !self.composer.picks_mode {
            edit.request_focus();
        }
        if edit.changed() {
            (self.composer.picker.lit, self.composer.picker.show_lit) = (0, true);
        }
        if self.composer.search.is_empty() {
            sm(theme::muted()).at(&painter, text.min, "Search models and accounts…");
        }

        // The two tabs.
        let tabs_top = field.bottom() + 14.0;
        let mut left = field.left() + 2.0;
        for (name, is_all) in [("Favorites", false), ("All models", true)] {
            let on = all == is_all;
            let look = sm(if on { theme::text() } else { theme::muted() }).weight(if on { 600.0 } else { 500.0 });
            let words = look.lay(&painter, name, 120.0);
            let spot = Rect::from_min_size(pos2(left, tabs_top), vec2(words.size().x, 26.0));
            let response = ui.interact(spot.expand2(vec2(6.0, 2.0)), ui.scope_id().with(("tab", name)), Sense::click());
            painter.galley(spot.min, words, theme::text());
            if on {
                let under = Rect::from_min_max(pos2(spot.left(), spot.bottom() - 2.0), spot.max);
                theme::fill(&painter, under, 1.0, theme::primary());
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Tab").clicked() {
                self.composer.picker.all = is_all;
                self.composer.search.clear();
                (self.composer.picker.lit, self.composer.picker.show_lit) = (0, true);
            }
            left = spot.right() + 18.0;
        }
        let aside =
            if all { "Ctrl+D adds to Favorites" } else { "Drag or Alt+↑↓ to rank · slot 1 starts new chats" };
        let aside = xs(theme::muted()).lay(&painter, aside, 340.0);
        painter.galley(pos2(field.right() - aside.size().x, tabs_top + 4.0), aside, theme::muted());
        painter.hline(area.x_range(), tabs_top + 27.0, stroke);

        // The lines, with what needs a newer agent below them.
        let below = self.newer_models(ui, all, &wanted, area.left() + 14.0, area.right() - 14.0, foot);
        let place = Rect::from_min_max(pos2(area.left() + 6.0, tabs_top + 32.0), pos2(area.right() - 6.0, below - 4.0));
        let mut items = Vec::new();
        let mut last = "";
        for line in &lines {
            if all && line.driver != last {
                last = &line.driver;
                items.push(Item::Group(line.driver.clone()));
            }
            items.push(Item::Line(line.clone()));
        }
        if has_old {
            items.push(Item::MoreOld(self.composer.picker.old));
        }
        if let Some(number) = self.draw_lines(ui, place, items, all, now) {
            take = Some(number);
        }
        if let Some(number) = take {
            if let Some(line) = lines.get(number) {
                let choice = self.choice_of(line, now);
                self.choose(choice);
                ui.close();
            } else if has_old {
                self.composer.picker.old = !self.composer.picker.old;
            }
        }

        // At the end: the switches of the model, the keys and the access.
        painter.hline(area.x_range(), foot, stroke);
        let choice = self.chosen_model();
        let end = self.toggles_in_picker(ui, &choice, pos2(area.left() + 12.0, foot + 9.0));
        let keys = if all {
            "↑↓ move   ←→ effort   Tab favorites   Enter use"
        } else {
            "↑↓ move   ←→ effort   1–9 slot   Tab all models"
        };
        let room = area.right() - 150.0 - end;
        if room > 120.0 {
            xs(tint(theme::muted(), 0.85)).within(&painter, pos2(end + 6.0, foot + 15.0), keys, room);
        }
        self.mode_in_picker(ui, area, foot);
    }

    /// The keys of the list, taken before the field to search in sees them. Gives the line that a key takes.
    #[allow(clippy::too_many_arguments)]
    fn picker_keys(
        &mut self,
        ui: &mut Ui,
        search_id: Id,
        lines: &[Line],
        count: usize,
        all: bool,
        empty: bool,
        now: &ModelSelection,
    ) -> Option<usize> {
        let typing = ui.memory(|memory| memory.has_focus(search_id) || memory.focused().is_none());
        if !typing {
            return None;
        }
        let mut take = None;
        let (tab, up, down, enter, left, right, star, raise, lower, out) = ui.input_mut(|input| {
            let mut key = |modifiers, key| input.consume_key(modifiers, key);
            let tab = key(Modifiers::NONE, Key::Tab) | key(Modifiers::SHIFT, Key::Tab);
            let (raise, lower) = (key(Modifiers::ALT, Key::ArrowUp), key(Modifiers::ALT, Key::ArrowDown));
            let (up, down) = (key(Modifiers::NONE, Key::ArrowUp), key(Modifiers::NONE, Key::ArrowDown));
            let enter = key(Modifiers::NONE, Key::Enter);
            // With words in the field the arrows move in them.
            let left = empty && key(Modifiers::NONE, Key::ArrowLeft);
            let right = empty && key(Modifiers::NONE, Key::ArrowRight);
            let star = key(Modifiers::COMMAND, Key::D);
            let out = empty && !all && key(Modifiers::NONE, Key::Delete);
            (tab, up, down, enter, left, right, star, raise, lower, out)
        });
        if empty && !all {
            let number = ui.input_mut(|input| {
                let number = input.events.iter().find_map(digit);
                input.events.retain(|event| digit(event).is_none());
                number
            });
            take = number.filter(|number| *number <= lines.len()).map(|number| number - 1);
        }
        let picker = &mut self.composer.picker;
        if tab {
            picker.all = !picker.all;
            (picker.lit, picker.show_lit) = (0, true);
            self.composer.search.clear();
            ui.ctx().request_repaint();
            return None;
        }
        if up || down || raise || lower {
            // egui would take the keyboard to another part of the window.
            ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        let picker = &mut self.composer.picker;
        if (up || down) && count > 0 {
            picker.lit = (picker.lit + if down { 1 } else { count - 1 }) % count;
            picker.show_lit = true;
        }
        if enter {
            take = Some(picker.lit);
        }
        let lit = picker.lit;
        let Some(line) = lines.get(lit).cloned() else { return take };
        if left || right {
            self.step_line_effort(&line, now, right, false);
        }
        if star {
            self.set_favorite_model(&line.instance, &line.slug, line.slot.is_none());
        }
        if !all && (raise || lower) {
            let to = if raise { lit.checked_sub(1) } else { Some(lit + 1).filter(|to| *to < lines.len()) };
            if let Some(to) = to {
                self.move_slot(lit, to);
                (self.composer.picker.lit, self.composer.picker.show_lit) = (to, true);
            }
        }
        if out {
            self.set_favorite_model(&line.instance, &line.slug, false);
        }
        take
    }

    /// Draws the lines and gives the one that was clicked, counted without the titles.
    fn draw_lines(
        &mut self,
        ui: &mut Ui,
        place: Rect,
        items: Vec<Item>,
        all: bool,
        now: &ModelSelection,
    ) -> Option<usize> {
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place));
        let mut out = None;
        let heights: Vec<f32> =
            items.iter().map(|item| if matches!(item, Item::Group(_)) { GROUP } else { LINE }).collect();
        let total: f32 = heights.iter().sum();
        let lit = self.composer.picker.lit;
        let show_lit = std::mem::take(&mut self.composer.picker.show_lit);
        let mut numbers = Vec::with_capacity(items.len());
        let mut number = 0;
        for item in &items {
            numbers.push((!matches!(item, Item::Group(_))).then_some(number));
            number += usize::from(!matches!(item, Item::Group(_)));
        }
        egui::ScrollArea::vertical().id_salt(("models", all)).auto_shrink(false).show(&mut inside, |ui| {
            let (whole, _) = ui.allocate_exact_size(vec2(place.width(), total.max(LINE)), Sense::hover());
            if items.is_empty() {
                let (of, title, line) = match all {
                    true => (Scene::Search, "No model found", ""),
                    false => (Scene::Sleep, "No favorites yet", "Press Tab and add some with Ctrl+D."),
                };
                crate::mascot::state(ui, place.with_min_y(whole.top()), of, title, line);
                return;
            }
            // A dragged slot follows the mouse, and the others make room for it.
            let mut order: Vec<usize> = (0..items.len()).collect();
            let held = if all { None } else { self.follow_slot(ui, whole.top(), &mut order) };
            let mut tops = vec![0.0; items.len()];
            let mut cursor = 0.0;
            for at in &order {
                tops[*at] = cursor;
                cursor += heights[*at];
            }
            let is_held = |at: usize| held.is_some_and(|(held, _)| held == at);
            let mut drawn: Vec<usize> = (0..items.len()).collect();
            drawn.sort_by_key(|at| is_held(*at));
            for at in drawn {
                let moving = Id::unique(("line of the models", all, at));
                let top = match held {
                    Some((held, top)) if held == at => motion::hold(ui.ctx(), moving, top),
                    _ => motion::toward(ui.ctx(), moving, tops[at], FOLD),
                };
                let row = Rect::from_min_size(whole.min + vec2(0.0, top), vec2(whole.width(), heights[at] - 2.0));
                let on = numbers[at] == Some(lit);
                if on && show_lit {
                    ui.scroll_to_rect(row, None);
                }
                match &items[at] {
                    Item::Group(driver) => {
                        provider_logo(ui.painter(), pos2(row.left() + 16.0, row.top() + 14.0), driver);
                        let name = crate::order::name_of(driver);
                        xs(theme::muted()).weight(600.0).at(
                            ui.painter(),
                            pos2(row.left() + 30.0, row.top() + 7.0),
                            name,
                        );
                    }
                    Item::MoreOld(shown) => {
                        let response = ui.interact(row, ui.scope_id().with("older models"), Sense::click());
                        theme::row(ui.painter(), row, 8.0, on || response.hovered());
                        let words = if *shown { "Show fewer models" } else { "Show older models" };
                        sm(if on { theme::text() } else { theme::muted() }).at(
                            ui.painter(),
                            row.min + vec2(12.0, 10.0),
                            words,
                        );
                        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            out = numbers[at];
                        }
                    }
                    Item::Line(line) => {
                        let look = Look { lit: on, held: is_held(at), all };
                        if self.draw_line(ui, row, line, now, &look, numbers[at].unwrap_or_default()) {
                            out = numbers[at];
                        }
                    }
                }
            }
        });
        out
    }

    /// Puts the dragged slot where the mouse has it. Gives it with its top.
    fn follow_slot(&mut self, ui: &Ui, top: f32, order: &mut Vec<usize>) -> Option<(usize, f32)> {
        let (from, grab) = self.composer.picker.held?;
        let mouse = ui.input(|input| input.pointer.interact_pos());
        let Some(mouse) = mouse.filter(|_| from < order.len()) else {
            self.composer.picker.held = None;
            return None;
        };
        order.remove(from);
        let others = vec![LINE; order.len()];
        let at = (mouse.y - grab - top).clamp(0.0, others.len() as f32 * LINE);
        let to = slot_at(&others, at);
        order.insert(to, from);
        if !ui.input(|input| input.pointer.primary_down()) {
            self.composer.picker.held = None;
            if to != from {
                self.move_slot(from, to);
                self.composer.picker.lit = to;
            }
        }
        Some((from, at))
    }

    /// One line: its slot, the model with its effort, the account and how much of the account is used. Gives
    /// whether it was clicked.
    fn draw_line(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        line: &Line,
        now: &ModelSelection,
        look: &Look,
        number: usize,
    ) -> bool {
        let sense = if look.all { Sense::click() } else { Sense::click_and_drag() };
        let response = ui.interact(row, ui.scope_id().with(("model line", &line.instance, &line.slug)), sense);
        if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
            self.composer.picker.lit = number;
        }
        if !look.all
            && response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            self.composer.picker.held = Some((number, start.y - row.top()));
        }
        let painter = ui.painter().clone();
        if look.held {
            theme::float_in(&painter, row, 8.0, theme::popup_control(), theme::popup_line());
        } else {
            theme::row(&painter, row, 8.0, look.lit);
        }
        let small = theme::row_small(look.lit);
        let middle = row.center().y;
        let mut left = row.left() + 10.0;
        if !look.all {
            let tag = Rect::from_min_size(pos2(left, middle - 9.0), vec2(20.0, 18.0));
            theme::fill(&painter, tag, 5.0, tint(theme::text(), if look.lit { 0.16 } else { 0.08 }));
            let digit = line.slot.map(|slot| slot.to_string()).unwrap_or_default();
            let digit =
                xs(if look.lit { theme::text() } else { theme::muted() }).weight(600.0).lay(&painter, &digit, 20.0);
            painter.galley(tag.center() - digit.size() / 2.0, digit, theme::text());
            left += 28.0;
        }
        self.quiet_mark(&painter, pos2(left + 8.0, middle), 16.0, &line.instance);
        left += 24.0;
        let choice = self.choice_of(line, now);
        let name = sm(theme::text()).weight(500.0).lay(&painter, crate::composer::short(&line.name), 150.0);
        let name_width = name.size().x;
        painter.galley(pos2(left, middle - name.size().y / 2.0), name, theme::text());
        left += name_width + 8.0;
        if let Some(effort) = self.effort_name(&choice) {
            if look.lit {
                let words = xs(theme::text()).lay(&painter, &effort, 80.0);
                let pill = Rect::from_min_size(pos2(left, middle - 10.0), vec2(words.size().x + 26.0, 20.0));
                let spot =
                    ui.interact(pill, ui.scope_id().with(("effort of", &line.instance, &line.slug)), Sense::click());
                theme::fill(&painter, pill, 6.0, tint(theme::text(), if spot.hovered() { 0.2 } else { 0.12 }));
                icons::GAUGE.draw(&painter, pos2(pill.left() + 10.0, middle), 11.0, theme::popup_row_icon());
                painter.galley(pos2(pill.left() + 19.0, middle - words.size().y / 2.0), words, theme::text());
                if spot.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Next effort, or ← →").clicked() {
                    self.step_line_effort(line, now, true, true);
                }
                left = pill.right() + 8.0;
            } else {
                left += xs(theme::muted()).within(&painter, pos2(left, middle - 7.0), &effort, 70.0) + 8.0;
            }
        }
        if self.is_line_chosen(line, now) {
            icons::CHECK.at(&painter, pos2(left, middle - 7.0), 14.0, theme::row_icon(look.lit));
            left += 20.0;
        }

        // From the right: the star, the two limits, and the account in what is left.
        let mut right = row.right() - 8.0;
        let spot = Rect::from_center_size(pos2(right - 12.0, middle), vec2(24.0, 24.0));
        if look.all || response.hovered() || look.lit {
            let named =
                if line.slot.is_some() { "Remove from Favorites (Ctrl+D)" } else { "Add to Favorites (Ctrl+D)" };
            let star = ui.interact(spot, ui.scope_id().with(("star", &line.instance, &line.slug)), Sense::click());
            let hover = if star.hovered() { 1.0 } else { 0.55 };
            if look.all {
                let color = if line.slot.is_some() { theme::info_text() } else { tint(theme::muted(), hover) };
                icons::STAR.draw(&painter, spot.center(), 13.0, color);
                if let Some(slot) = line.slot {
                    let words = xs(theme::info_text()).weight(600.0).lay(&painter, &slot.to_string(), 20.0);
                    painter.galley(
                        pos2(spot.left() - words.size().x + 2.0, middle - words.size().y / 2.0),
                        words,
                        theme::muted(),
                    );
                }
            } else {
                icons::X.draw(&painter, spot.center(), 13.0, tint(theme::muted(), hover));
            }
            if star.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(named).clicked() {
                self.set_favorite_model(&line.instance, &line.slug, line.slot.is_none());
            }
        }
        right = spot.left() - 14.0;
        let provider = self.config.provider(&line.instance);
        let readings = provider.map(|it| readings_for(it, &line.slug, self.now)).unwrap_or_default();
        for reading in readings.iter().rev() {
            right = meter(&painter, right, middle, reading, small) - 12.0;
        }
        let email = self.email_of(&line.instance).unwrap_or_else(|| self.config.account_name(&line.instance));
        if right - left > 40.0 {
            if let Some(color) = self.account_color(&line.instance) {
                painter.circle_filled(pos2(left + 3.5, middle), 3.5, color);
                left += 12.0;
            }
            xs(small).within(&painter, pos2(left, middle - 7.0), &email, right - left);
        }
        let cursor = if look.held { CursorIcon::Grabbing } else { CursorIcon::PointingHand };
        let clicked = response.clicked_by(PointerButton::Primary) && !look.held;
        response.on_hover_cursor(cursor);
        clicked
    }
}

/// How much of one limit is used, ending at `right`: `5h ▬▬▬ 34%`. Gives where it begins.
fn meter(painter: &Painter, right: f32, middle: f32, reading: &Reading, small: egui::Color32) -> f32 {
    let number = xs(theme::text()).weight(500.0).lay(painter, &format!("{:.0}%", reading.used), 40.0);
    painter.galley(pos2(right - number.size().x, middle - number.size().y / 2.0), number, theme::text());
    let track = Rect::from_min_max(pos2(right - 66.0, middle - 2.0), pos2(right - 34.0, middle + 2.0));
    theme::fill(painter, track, 2.0, tint(theme::text(), 0.12));
    let used = track.with_max_x(track.left() + track.width() * reading.used.clamp(0.0, 100.0) / 100.0);
    theme::fill(painter, used, 2.0, color_in_popup(reading.used));
    let name = xs(small).lay(painter, reading.short(), 40.0);
    let start = track.left() - 5.0 - name.size().x;
    painter.galley(pos2(start, middle - name.size().y / 2.0), name, small);
    start
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    fn one(instance: &str, model: &str) -> ModelSelection {
        ModelSelection { instance_id: instance.to_owned(), model: model.to_owned(), options: None }
    }

    #[test]
    fn slots_follow_their_rank() {
        let (mut app, mut wire) = fake::window();
        crate::shots::tests::with_accounts(&mut app);
        let first = [
            one("claude-work", "claude-opus-4-5"),
            one("claude-home", "claude-sonnet-4-5"),
            one("codex", "gpt-5.2-codex"),
        ];
        assert_eq!(app.slots(), first);
        app.move_slot(2, 0);
        assert_eq!(app.slots()[0], one("codex", "gpt-5.2-codex"));
        let (_, asked) = wire.asked("server.updateSettings");
        assert_eq!(asked["patch"]["favorites"][0], json!({ "provider": "codex", "model": "gpt-5.2-codex" }));
        assert!(asked["patch"]["accountPriority"].is_null(), "the rank moves no chats");
        app.move_slot(0, 2);
        assert_eq!(app.slots(), first);
        app.set_favorite_model("claude-home", "claude-haiku-4-5", true);
        assert_eq!(app.slots().last(), Some(&one("claude-home", "claude-haiku-4-5")));
        app.set_favorite_model("codex", "gpt-5.2-codex", false);
        assert_eq!(app.slots().len(), 3);
    }

    #[test]
    fn new_chats_start_with_the_first_slot() {
        let (mut app, _wire) = fake::window();
        crate::shots::tests::with_accounts(&mut app);
        app.config.settings["favorites"] = json!([{ "provider": "codex", "model": "gpt-5.2" }]);
        assert_eq!(app.new_model(), one("codex", "gpt-5.2"));
    }

    #[test]
    fn a_pool_of_models_has_its_own_limits() {
        let at = |group: &str, used: f64| json!({ "kind": "session", "group": group, "usedPercent": used });
        let windows = json!([at("Gemini Models", 10.0), at("Claude and GPT models", 70.0)]);
        let provider = json!({ "usageLimits": { "windows": windows } });
        assert_eq!(readings_for(&provider, "gemini-3-pro", 0)[0].used, 10.0);
        assert_eq!(readings_for(&provider, "claude-sonnet-4-5", 0)[0].used, 70.0);
    }

    #[test]
    fn search_finds_models_and_accounts_of_all_agents() {
        let (mut app, _wire) = fake::window();
        crate::shots::tests::with_accounts(&mut app);
        let now = one("claude-work", "claude-opus-4-5");
        let found = app.all_lines("home sonnet", false, &now);
        assert_eq!(found.iter().map(|line| line.instance.as_str()).collect::<Vec<_>>(), ["claude-home"]);
        assert_eq!(found[0].slot, Some(2));
        assert_eq!(app.all_lines("gpt", false, &now).len(), 2);
    }
}
