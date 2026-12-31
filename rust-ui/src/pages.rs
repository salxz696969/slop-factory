//! The pages over the window: settings, the activity log with the ideas, and what is not there yet.

use crate::app::{App, Topic};
use crate::bar::icon_control;
use crate::composer::{button, take_enter, take_shortcut};
use crate::log::Answer;
use crate::motion;
use crate::palette::{idea_field, scrim};
use crate::spend::{Spend, TABS};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const IDEA_FOOTER: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Settings,
    Usage,
    Activity,
    Upstream,
}

impl Sheet {
    pub fn name(self) -> &'static str {
        match self {
            Sheet::Settings => "Settings",
            Sheet::Usage => "Usage",
            Sheet::Activity => "Activity",
            Sheet::Upstream => "T3 Code updates",
        }
    }
}

/// What the open page holds.
#[derive(Default)]
pub struct Pages {
    ideas_shown: bool,
    /// Of the settings the page with the themes is in front.
    pub look_shown: bool,
    pub week: bool,
    pub all_times: bool,
    pub events: Option<Result<Vec<Value>, String>>,
    ideas: Option<Result<Vec<Value>, String>>,
    idea_undo: bool,
    idea_edit: Option<(String, String)>,
    idea_edit_saving: bool,
    idea_selected: BTreeSet<String>,
    pub new_idea: String,
    pub account: Option<String>,
    pub spend: Spend,
    /// Text of a setting while it is typed, by its account and name.
    pub typing: BTreeMap<String, String>,
    /// A new variable of an account, before it has a name and a value.
    pub variable: Option<(String, String)>,
}

fn list_of(answer: Result<Value, String>, name: &str) -> Result<Vec<Value>, String> {
    answer.map(|mut answer| match answer[name].take() {
        Value::Array(list) => list,
        _ => Vec::new(),
    })
}

/// Words of which one is on. Gives the place of another one that was chosen.
pub fn segments(
    ui: &Ui,
    right: f32,
    top: f32,
    names: &[&str],
    on: usize,
    hints: &[String],
    keys: &[String],
) -> Option<usize> {
    let painter = ui.painter();
    let words: Vec<_> = names.iter().map(|name| sm(theme::text()).weight(500.0).lay(painter, name, 200.0)).collect();
    let extra = |i: usize| {
        keys.get(i).map_or(0.0, |s| {
            let w = crate::bar::keys_width(painter, s);
            if w > 0.0 { w + 8.0 } else { 0.0 }
        })
    };
    let tabs = !keys.is_empty() && ui.clip_rect().width() > 540.0;
    let width: f32 = (if tabs { (0..names.len()).map(extra).sum::<f32>() } else { 0.0 })
        + words.iter().map(|words| words.size().x + 24.0).sum::<f32>()
        + 2.0;
    let whole = Rect::from_min_size(pos2(right - width, top), vec2(width, 28.0));
    theme::fill(painter, whole, 8.0, theme::popup_control());
    let mut left = whole.left() + 2.0;
    let mut chosen = None;
    for (place, words) in words.into_iter().enumerate() {
        let w = words.size().x + 22.0 + if tabs { extra(place) } else { 0.0 };
        let rect = Rect::from_min_size(pos2(left, top + 2.0), vec2(w, 24.0));
        if place == on {
            crate::key::still(painter, rect.with_max_y(rect.bottom() - 1.0), 7.0, theme::popup_active());
        }
        let response = ui.interact(rect, ui.scope_id().with((names[place], place)), Sense::click());
        let lit = place == on || response.hovered();
        let color = if lit { theme::text() } else { theme::muted() };
        painter.galley_with_override_text_color(rect.min + vec2(11.0, 2.0), words, color);
        if tabs && let Some(key) = keys.get(place) {
            crate::bar::keys(painter, rect.right() - 8.0, rect.center().y, w, key, lit);
        }
        let hint = hints.get(place).map_or(names[place], String::as_str);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() && place != on {
            chosen = Some(place);
        }
        left = rect.right() + 2.0;
    }
    chosen
}

/// Two words of which one is on, as the web app has them for a choice of two.
pub fn pair(ui: &Ui, right: f32, top: f32, names: [&str; 2], second: &mut bool) -> bool {
    let chosen = segments(ui, right, top, &names, usize::from(*second), &[], &[]);
    *second ^= chosen.is_some();
    chosen.is_some()
}

pub fn switch(ui: &Ui, at: egui::Pos2, name: &str, on: bool) -> Response {
    let rect = Rect::from_min_size(at, vec2(30.0, 18.0));
    let response = ui.interact(rect.expand(4.0), ui.scope_id().with(("switch", name)), Sense::click());
    let goal = f32::from(u8::from(on));
    let color = motion::toward(ui.ctx(), response.id.with("color"), goal, motion::SLOWER);
    let thumb = motion::toward(ui.ctx(), response.id.with("thumb"), goal, motion::THUMB);
    theme::fill(ui.painter(), rect, 9.0, motion::blend(theme::popup_active(), theme::primary(), color));
    let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, thumb);
    let thumb = motion::blend(egui::Color32::WHITE, theme::on_primary(), color);
    ui.painter().circle_filled(pos2(x, rect.center().y), 6.5, thumb);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(name)
}

/// How large a page over the window is. A small window has no room for a wide edge around it.
pub fn sheet_size(window: egui::Vec2) -> egui::Vec2 {
    let usual = (window - vec2(160.0, 80.0)).min(vec2(1280.0, 1000.0));
    usual.max((window - vec2(32.0, 24.0)).min(vec2(760.0, 480.0)))
}

impl App {
    pub fn open_sheet(&mut self, sheet: Sheet) {
        self.sheet = Some(sheet);
        self.order.let_go();
        match sheet {
            Sheet::Activity => self.load_activity(),
            Sheet::Upstream => self.look_at_upstream(true),
            Sheet::Usage => {
                self.resets.forget();
                self.read_limits(false);
                if self.stored.usage_tab > 0 {
                    self.read_spend(true, false);
                }
            }
            Sheet::Settings => {
                self.shortcut_page.shown = false;
                self.pages.look_shown = false;
                self.ask("server.refreshProviders", json!({}), Topic::Quiet);
            }
        }
    }

    pub fn load_activity(&mut self) {
        self.send_log();
        let now = chrono::Local::now();
        let days = if self.pages.week { i64::from(chrono::Datelike::weekday(&now).num_days_from_monday()) } else { 0 };
        let start = (now.date_naive() - chrono::Days::new(days as u64)).and_hms_opt(0, 0, 0).unwrap_or_default();
        let start = start.and_local_timezone(chrono::Local).earliest().unwrap_or(now).with_timezone(&chrono::Utc);
        let since = start.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.post_activity(json!({ "op": "read", "since": since }), |outcome| Some(Answer::Events(outcome)));
        self.load_ideas();
    }

    pub fn hear_activity(&mut self) {
        while let Ok(answer) = self.log.receive.try_recv() {
            match answer {
                Answer::Events(outcome) => self.pages.events = Some(list_of(outcome, "events")),
                Answer::Ideas(outcome) => self.hear_ideas(outcome),
                Answer::IdeaEdited(outcome) => {
                    self.pages.idea_edit_saving = false;
                    if outcome.as_ref().is_ok_and(|answer| answer["editSaved"] == true) {
                        self.pages.idea_edit = None;
                    } else if outcome.is_ok() {
                        self.say("This idea changed elsewhere. Close the edit and try again.");
                    }
                    self.hear_ideas(outcome);
                }
                Answer::Saved(outcome) => {
                    self.idea_saved(outcome.is_ok());
                    if outcome.is_ok() {
                        self.hear_ideas(outcome);
                    }
                }
                Answer::Tips(outcome) => self.hear_tips(outcome),
                Answer::Upstream(outcome) => self.hear_upstream(outcome, false),
                Answer::UpstreamChosen(outcome) => self.hear_upstream(outcome, true),
                Answer::Link(outcome) => self.hear_link(outcome),
                Answer::Revoked(outcome) => {
                    if let Err(problem) = outcome {
                        self.say(format!("The access was not taken back. {problem}"));
                    }
                }
                Answer::Cleared(outcome) => match outcome {
                    Ok(_) => self.load_activity(),
                    Err(_) => self.say("The activity log could not be deleted"),
                },
            }
        }
    }

    pub fn sheet_window(&mut self, ui: &mut Ui) {
        self.follow_access();
        self.follow_sign_in();
        self.link_window(ui);
        self.phone_window(ui);
        self.new_account_window(ui);
        let Some(sheet) = self.sheet else { return };
        // Escape closes only the menu that is open over the page.
        let menu = egui::Popup::is_any_open(ui.ctx());
        let busy = menu
            || self.update.open
            || self.machine.makes_link()
            || self.new_account.is_some()
            || self.idea.open
            || self.palette.open
            || self.file_picker.open
            || self.question.is_some()
            || self.writes_shortcut()
            || self.order.is_dragging();
        let mut close = !busy && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let window = ui.ctx().content_rect();
        let size = sheet_size(window.size());
        let modal = egui::Modal::new(egui::Id::unique("sheet")).frame(theme::frame(16));
        let shown = modal.backdrop_color(scrim()).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let painter = ui.painter().clone();
            let title = match sheet {
                Sheet::Activity if self.pages.ideas_shown => "Ideas",
                Sheet::Settings if self.shortcut_page.shown => "Shortcuts",
                Sheet::Settings if self.pages.look_shown => "Look",
                _ => sheet.name(),
            };
            theme::title(theme::text()).label(ui, rect.min + vec2(20.0, 12.0), title);
            theme::rule(&painter, rect.left(), rect.right(), rect.top() + 48.0, theme::border());
            let cross = Rect::from_min_size(pos2(rect.right() - 36.0, rect.top() + 9.5), vec2(28.0, 28.0));
            if icon_control(ui, cross, "Close", icons::X, 16.0, theme::muted()).on_hover_text("Close (Esc)").clicked() {
                close = true;
            }
            let body = rect.with_min_y(rect.top() + 49.0);
            match sheet {
                Sheet::Settings => {
                    let (right, top) = (cross.left() - 8.0, rect.top() + 9.5);
                    let names = ["Settings", "Look", "Shortcuts"];
                    let on = if self.shortcut_page.shown { 2 } else { usize::from(self.pages.look_shown) };
                    if let Some(chosen) = segments(ui, right, top, &names, on, &[], &[]) {
                        (self.pages.look_shown, self.shortcut_page.shown) = (chosen == 1, chosen == 2);
                    }
                    if self.pages.look_shown {
                        self.look_page(ui, body);
                    } else if self.shortcut_page.shown {
                        self.shortcuts_page(ui, body);
                    } else {
                        self.settings_page(ui, body);
                    }
                }
                Sheet::Upstream => self.upstream_page(ui, body),
                Sheet::Activity => {
                    pair(ui, cross.left() - 8.0, rect.top() + 9.5, ["Activity", "Ideas"], &mut self.pages.ideas_shown);
                    if self.pages.ideas_shown {
                        self.ideas_page(ui, body);
                    } else {
                        self.activity_page(ui, body);
                    }
                }
                Sheet::Usage => {
                    let on = usize::from(self.stored.usage_tab).min(2);
                    let commands = ["usage.limits", "usage.cost", "usage.tokens"];
                    let hints = std::array::from_fn::<_, 3, _>(|i| self.with_keys(TABS[i], commands[i]));
                    if let Some(tab) = segments(
                        ui,
                        cross.left() - 8.0,
                        rect.top() + 9.5,
                        &TABS,
                        on,
                        &hints,
                        &commands.map(|c| self.shortcuts.label(c)),
                    ) {
                        self.stored.usage_tab = tab as u8;
                        self.order.let_go();
                        if on == 0 {
                            self.read_spend(true, false);
                        }
                    }
                    match on {
                        0 => self.usage_page(ui, body),
                        tab => self.spend_page(ui, body, tab == 1),
                    }
                }
            }
        });
        if close || (shown.backdrop_response.clicked() && !busy) {
            self.sheet = None;
            self.shortcut_page.writes = false;
            self.composer.focus = true;
        }
    }

    pub fn delete_log(&mut self) {
        self.post_activity(json!({ "op": "clear" }), |outcome| Some(Answer::Cleared(outcome)));
    }

    fn ideas_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 60.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let field = Rect::from_min_size(pos2(left, area.top() + 24.0), vec2(width, 60.0));
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        let enter = !self.editing_idea() && !menu_open && ui.input_mut(take_enter).is_some();
        idea_field(ui, field, &mut self.pages.new_idea, false);
        let bar_y = field.bottom() + 12.0;
        xs(theme::muted()).label(ui, pos2(field.left(), bar_y + 4.0), "Enter saves in");
        self.idea_picker(ui, pos2(field.left() + 86.0, bar_y), (width - 90.0).clamp(80.0, 280.0));
        if enter && !self.pages.new_idea.trim().is_empty() && self.idea.saving.is_none() {
            self.save_idea(true);
        }
        let mut change = None;
        let footer_top = area.bottom() - IDEA_FOOTER;
        let list = area.with_min_y(field.bottom() + 48.0).with_max_y(footer_top - 4.0);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("ideas").auto_shrink(false).show(&mut inside, |ui| {
            change = self.idea_list(ui, left, width, false);
        });
        if let Some(change) = change {
            self.change_idea(change);
        }
        if let Some(change) = self.idea_footer(ui, left, width, footer_top) {
            self.change_idea(change);
        }
    }

    pub fn load_ideas(&self) {
        self.post_activity(json!({ "op": "ideas" }), |outcome| Some(Answer::Ideas(outcome)));
    }

    pub fn change_idea(&mut self, change: Value) {
        if change["op"] == "idea.edit" {
            self.pages.idea_edit_saving =
                self.post_activity(change, |outcome| Some(Answer::IdeaEdited(outcome))).is_some();
            if !self.pages.idea_edit_saving {
                self.say("Could not save the edit.");
            }
        } else {
            self.post_activity(change, |outcome| Some(Answer::Ideas(outcome)));
        }
    }

    fn hear_ideas(&mut self, outcome: Result<Value, String>) {
        if let Ok(answer) = &outcome {
            self.pages.idea_undo = answer["canUndo"] == true;
            let ideas = list_of(outcome, "ideas");
            if let Ok(ideas) = &ideas {
                self.pages.idea_selected.retain(|source| {
                    ideas.iter().any(|idea| idea["done"] == false && idea["source"].as_str() == Some(source.as_str()))
                });
            }
            self.pages.ideas = Some(ideas);
        } else if self.pages.ideas.is_some() {
            self.say("Could not update the ideas.");
        } else {
            self.pages.ideas = Some(list_of(outcome, "ideas"));
        }
    }

    pub fn editing_idea(&self) -> bool {
        self.pages.idea_edit.is_some()
    }

    pub fn cancel_idea_edit(&mut self) {
        if !self.pages.idea_edit_saving {
            self.pages.idea_edit = None;
        }
    }

    pub fn idea_footer(&self, ui: &mut Ui, left: f32, width: f32, top: f32) -> Option<Value> {
        let painter = ui.painter();
        theme::rule(painter, left, left + width, top, theme::border());
        let done = Rect::from_min_size(pos2(left + width - 128.0, top + 11.0), vec2(128.0, 28.0));
        if self.pages.idea_selected.is_empty() {
            let words = sm(tint(theme::muted(), 0.6)).weight(500.0).lay(painter, "Mark as done", done.width());
            painter.galley(done.center() - words.size() / 2.0, words, theme::muted());
        } else if button(ui, done, "Mark as done", "Mark selected ideas as done", true).clicked() {
            return Some(json!({ "op": "idea.done_many", "sources": self.pages.idea_selected }));
        }
        if self.pages.idea_undo {
            let undo = Rect::from_min_size(pos2(left, top + 11.0), vec2(64.0, 28.0));
            if button(ui, undo, "Undo", "Undo the last idea change", false).clicked() {
                return Some(json!({ "op": "idea.undo" }));
            }
        }
        None
    }

    /// The popup on a whole page, with what was typed in it.
    pub fn open_idea_page(&mut self) {
        self.idea.open = false;
        if self.pages.new_idea.trim().is_empty() {
            self.pages.new_idea = std::mem::take(&mut self.idea.text);
        }
        self.pages.ideas_shown = true;
        self.open_sheet(Sheet::Activity);
    }

    /// The ideas by project, and what a click changes. The popup leaves out the dates.
    pub fn idea_list(&mut self, ui: &mut Ui, left: f32, width: f32, small: bool) -> Option<Value> {
        ui.spacing_mut().item_spacing.y = 0.0;
        let room =
            |ui: &mut Ui, height: f32| ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0;
        let say = |ui: &mut Ui, words: &str| {
            let words = sm(theme::muted()).wrap(ui.painter(), words, width);
            let space = room(ui, words.size().y + 16.0);
            theme::label(ui, pos2(left, space.top()), words, theme::muted());
        };
        let ideas = match self.pages.ideas.as_ref()? {
            Ok(ideas) => ideas,
            Err(_) => {
                say(ui, "Your ideas could not be read. Close this and open it again.");
                return None;
            }
        };
        let groups = by_project(ideas, &self.idea_place());
        if groups.is_empty() {
            crate::mascot::state_band(
                ui,
                280.0,
                crate::mascot::Scene::Idea,
                "No ideas yet",
                "Write one down before it is gone.",
            );
        }
        let (mut change, mut place) = (None, 0);
        for (number, (name, ideas)) in groups.iter().enumerate() {
            let above = if number == 0 { 0.0 } else { 10.0 };
            let head = room(ui, above + 32.0);
            let line = head.top() + above;
            let sign = Rect::from_min_size(pos2(left + 1.0, line + 3.0), vec2(16.0, 16.0));
            match self.project_named(name) {
                Some(project) => self.project_icon(ui, sign, &project),
                None => icons::LIGHTBULB.draw(ui.painter(), sign.center(), 14.0, theme::muted()),
            }
            let id = ui.scope_id().with(("ideas project", name));
            sm(theme::text()).weight(500.0).selectable(ui, pos2(left + 28.0, line + 1.0), name, width - 28.0, id);
            for idea in ideas {
                let source = idea["source"].as_str().unwrap_or_default();
                let text = idea["text"].as_str().unwrap_or_default();
                if let Some((_, draft)) = self.pages.idea_edit.as_mut().filter(|(known, _)| known == source) {
                    let row = room(ui, 112.0);
                    let field = Rect::from_min_size(pos2(left, row.top()), vec2(width, 65.0));
                    ui.push_id(("edit idea", place), |ui| idea_field(ui, field, draft, false));
                    let save = Rect::from_min_size(pos2(field.right() - 64.0, field.bottom() + 6.0), vec2(64.0, 28.0));
                    let cancel = save.translate(vec2(-72.0, 0.0));
                    if !self.pages.idea_edit_saving {
                        if button(ui, save, "Save", "Save this idea", true).clicked() && !draft.trim().is_empty() {
                            change = Some(json!({ "op": "idea.edit", "source": source, "text": draft.trim() }));
                        }
                        if button(ui, cancel, "Cancel", "Cancel editing this idea", false).clicked() {
                            self.pages.idea_edit = None;
                        }
                    }
                    place += 1;
                    continue;
                }
                let finished = idea["done"] == true;
                let selected = self.pages.idea_selected.contains(source);
                let color = if finished { theme::muted() } else { theme::text() };
                let words = sm(color).wrap(ui.painter(), text, width - 86.0);
                let high = words.size().y.max(20.0);
                let top = room(ui, high + if small { 12.0 } else { 36.0 }).top();
                let tick = Rect::from_min_size(pos2(left, top + 1.0), vec2(18.0, 18.0));
                let response = ui.interact(tick.expand(3.0), ui.scope_id().with(("tick", place)), Sense::click());
                theme::outline(
                    ui.painter(),
                    tick,
                    4.0,
                    if finished { theme::primary() } else { tint(theme::text(), 0.5) },
                );
                if finished || selected {
                    theme::fill(ui.painter(), tick, 4.0, theme::primary());
                    icons::CHECK.draw(ui.painter(), tick.center(), 12.0, theme::on_primary());
                }
                let hint = if finished { "Reopen idea" } else { "Select idea" };
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint).clicked() {
                    if finished {
                        change = Some(json!({ "op": "idea.done", "source": source, "done": false }));
                    } else if !self.pages.idea_selected.remove(source) {
                        self.pages.idea_selected.insert(source.to_owned());
                    }
                }
                let id = ui.scope_id().with(("idea text", idea["source"].as_str().unwrap_or_default(), place));
                theme::selectable(ui, pos2(left + 28.0, top), words, color, id);
                if !small {
                    let written = idea["written"].as_str().unwrap_or_default();
                    let written = written.split_once(", in ").map_or(written, |(time, _)| time);
                    let at = pos2(left + 28.0, top + high + 2.0);
                    xs(theme::muted()).selectable(ui, at, written, width - 28.0, id.with("date"));
                }
                let bin = Rect::from_min_size(pos2(left + width - 24.0, top - 2.0), vec2(24.0, 24.0));
                let edit = bin.translate(vec2(-26.0, 0.0));
                let edit = icon_control(ui, edit, &format!("Edit idea {place}"), icons::PENCIL, 14.0, theme::muted());
                if edit.on_hover_text("Edit idea").clicked() && !self.pages.idea_edit_saving {
                    self.pages.idea_edit = Some((source.to_owned(), text.to_owned()));
                }
                let bin = icon_control(ui, bin, &format!("Delete idea {place}"), icons::TRASH_2, 14.0, theme::muted());
                if bin.on_hover_text("Delete idea").clicked() {
                    change = Some(json!({ "op": "idea.delete", "source": idea["source"] }));
                }
                place += 1;
            }
        }
        room(ui, 8.0);
        change
    }

    pub(crate) fn project_named(&self, name: &str) -> Option<String> {
        if name == crate::bar::HOME {
            return self.laptop.clone();
        }
        self.shell.projects.iter().find(|project| project.title == name).map(|project| project.id.clone())
    }
}

/// Ideas without a project.
const OTHER: &str = "Other";

/// The project in front comes first and then the one with the newest idea. In each, the open ones come first.
fn by_project<'a>(ideas: &'a [Value], front: &str) -> Vec<(&'a str, Vec<&'a Value>)> {
    let mut groups: Vec<(&str, Vec<&Value>)> = Vec::new();
    // The file has the oldest first, and the person wants to see the newest.
    let (done, open): (Vec<_>, Vec<_>) = ideas.iter().rev().partition(|idea| idea["done"] == true);
    for idea in open.into_iter().chain(done) {
        let name = idea["project"].as_str().unwrap_or(OTHER);
        match groups.iter_mut().find(|(known, _)| *known == name) {
            Some((_, all)) => all.push(idea),
            None => groups.push((name, vec![idea])),
        }
    }
    groups.sort_by_key(|(name, _)| (*name != front, *name == OTHER));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ideas_stand_below_their_project() {
        let idea =
            |text: &str, project: Option<&str>, done: bool| json!({ "text": text, "project": project, "done": done });
        let ideas = [
            idea("1", Some("a"), false),
            idea("2", Some("b"), true),
            idea("3", Some("a"), true),
            idea("4", None, false),
            idea("5", Some("c"), false),
            idea("6", Some("a"), false),
        ];
        let told = || -> Vec<String> {
            let line = |(name, ideas): (&str, Vec<&Value>)| {
                let texts: Vec<_> = ideas.iter().filter_map(|idea| idea["text"].as_str()).collect();
                format!("{name} {}", texts.join(""))
            };
            by_project(&ideas, "c").into_iter().map(line).collect()
        };
        assert_eq!(told(), ["c 5", "a 613", "b 2", "Other 4"]);
    }
}
