//! Capture the next shortcut while the settings field has focus.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::commands::{ACTIONS, Action, FIXED, Part};
use crate::composer::button;
use crate::keyboard::field_id;
use crate::keys::{as_typed, read};
use crate::pages::Sheet;
use crate::reader::Hint;
use crate::shortcuts::usual_chords;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Key, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The method of the Rust server for this, see `rust/src/shortcuts.rs`.
const CHANGE: &str = "slopFactory.changeShortcuts";
const BOX: f32 = 224.0;
const BAR: f32 = 56.0;
/// Boxes so far outside of what is seen are drawn too, so that Tab finds the next one.
const AROUND: f32 = 160.0;

#[derive(Default)]
pub struct ShortcutPage {
    /// This page is in front in the settings.
    pub shown: bool,
    pub search: String,
    /// What is in a box as long as it is not saved.
    typing: BTreeMap<&'static str, String>,
    problems: BTreeMap<&'static str, String>,
    /// A box had the keyboard in the last picture.
    pub writes: bool,
    /// The file cannot be read.
    pub broken: bool,
}

/// Where a row and its parts are.
struct Row {
    left: f32,
    width: f32,
    /// The box stands below the name, where both have no room beside each other.
    below: bool,
}

impl App {
    pub fn open_shortcut_page(&mut self) {
        self.open_sheet(Sheet::Settings);
        self.shortcut_page.shown = true;
        self.pages.look_shown = false;
        self.peek.clear_held_cache();
    }

    /// While keys are typed as words, none of them does what it is for.
    pub fn writes_shortcut(&self) -> bool {
        (self.shortcut_page.writes && self.sheet == Some(Sheet::Settings)) || self.peek.is_editing()
    }

    /// The actions that fit the words above the list: by name, or by their keys.
    fn shortcuts_to_show(&self) -> Vec<&'static Action> {
        let words = self.shortcut_page.search.trim().to_lowercase();
        let typed = read(&words).unwrap_or_default();
        let has = |action: &&Action| {
            let chords = self.shortcuts.chords(action.id);
            typed.iter().any(|typed| chords.iter().any(|chord| chord.usual() == typed.usual()))
        };
        let exact: Vec<&Action> = ACTIONS.iter().filter(has).collect();
        if !exact.is_empty() && typed.iter().any(|chord| chord.modifiers.any()) {
            return exact;
        }
        let fits = |action: &&Action| {
            let keys = as_typed(&self.shortcuts.chords(action.id));
            let place = self.shortcuts.place(action.id);
            let all = [&self.action_name(action), action.name, action.words, action.part.name(), place, &keys];
            let all = all.join(" ").to_lowercase();
            words.split_whitespace().all(|word| all.contains(word))
        };
        ACTIONS.iter().filter(fits).collect()
    }

    pub fn shortcuts_page(&mut self, ui: &mut Ui, area: Rect) {
        let was_writing = std::mem::take(&mut self.shortcut_page.writes);
        // Some systems send the letter of a key that is held with Alt. With Ctrl besides it is a sign of the keyboard.
        ui.input_mut(|input| {
            if input.modifiers.alt && !input.modifiers.ctrl {
                input.events.retain(|event| !matches!(event, egui::Event::Text(_)));
            }
        });
        let width = (area.width() - 40.0).min(848.0);
        let left = area.center().x - width / 2.0;
        let painter = ui.painter().clone();
        let changed = ACTIONS.iter().any(|action| self.shortcuts.is_changed(action.id));
        let all = if width < 420.0 { "All back" } else { "Put all back" };
        let wide = if width < 420.0 { 72.0 } else { 100.0 };
        let end = if changed { wide + 12.0 } else { 0.0 };
        let field = Rect::from_min_size(pos2(left, area.top() + 14.0), vec2(width - end, 32.0));
        self.shortcut_search(ui, field);
        let place = Rect::from_min_size(pos2(left + width - wide, area.top() + 14.0), vec2(wide, 32.0));
        if changed && button(ui, place, all, "Put all shortcuts back", false).clicked() {
            self.question = Some(Question::PutShortcutsBack);
        }
        let mut top = area.top() + BAR;
        if self.shortcut_page.broken {
            let words = "keybindings.json in the data folder is not valid JSON. Until it is repaired the usual keys count, and nothing is saved here.";
            let words = xs(theme::error_text()).size(12.0, 18.0).wrap(&painter, words, width - 34.0);
            let height = words.size().y + 8.0;
            theme::label(ui, pos2(left + 17.0, top), words, theme::error_text());
            top += height;
        }
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area.with_min_y(top)));
        inside.shrink_clip_rect(area.with_min_y(top));
        let row = Row { left, width, below: width < 540.0 };
        let shown = self.shortcuts_to_show();
        egui::ScrollArea::vertical().id_salt("shortcuts").auto_shrink(false).show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let mut y = corner.y;
            let searches = !self.shortcut_page.search.trim().is_empty();
            if !searches {
                let hint = "Click a shortcut and press your keys. Enter saves, Backspace clears and Escape cancels.";
                let hint = xs(theme::muted()).size(12.0, 18.0).wrap(ui.painter(), hint, width - 34.0);
                let height = hint.size().y;
                theme::selectable(ui, pos2(left + 17.0, y), hint, theme::muted(), ui.scope_id().with("shortcuts help"));
                y += height + 20.0;
            }
            for part in Part::ALL {
                let actions: Vec<&Action> = shown.iter().copied().filter(|action| action.part == part).collect();
                if !actions.is_empty() {
                    y = self.card(ui, &row, y, part.name(), actions.len(), |app, ui, place, y| {
                        app.shortcut_row(ui, &row, y, actions[place])
                    });
                }
            }
            let words = self.shortcut_page.search.trim().to_lowercase();
            let fits = |(name, keys, place): &&(&str, &str, &str)| {
                let all = format!("{name} {place} {keys}").to_lowercase();
                words.split_whitespace().all(|word| all.contains(word))
            };
            let fixed: Vec<_> = FIXED.iter().filter(fits).collect();
            if !fixed.is_empty() {
                y = self.card(ui, &row, y, "These stay as they are", fixed.len(), |_, ui, place, y| {
                    fixed_row(ui, &row, y, fixed[place])
                });
            }
            if shown.is_empty() && fixed.is_empty() {
                let place = Rect::from_min_max(pos2(left, y), pos2(area.right() - 40.0, y + 240.0));
                crate::mascot::state(ui, place, crate::mascot::Scene::Search, "No action fits these words", "");
                y += 250.0;
            }
            ui.allocate_rect(Rect::from_min_max(corner, pos2(area.right() - 16.0, y)), Sense::hover());
        });
        if was_writing != self.shortcut_page.writes {
            ui.ctx().request_repaint();
        }
    }

    fn shortcut_search(&mut self, ui: &mut Ui, field: Rect) {
        let painter = ui.painter().clone();
        theme::fill(&painter, field, 8.0, theme::popup_field());
        icons::SEARCH.at(&painter, field.min + vec2(10.0, 8.0), 16.0, theme::muted());
        let inner = Rect::from_min_max(field.min + vec2(34.0, 6.0), field.max - vec2(10.0, 6.0));
        let edit = egui::TextEdit::singleline(&mut self.shortcut_page.search).frame(egui::Frame::NONE);
        let edit = edit
            .id(field_id(ui, "search shortcuts"))
            .margin(egui::Margin::ZERO)
            .font(sm(theme::text()).format().font_id);
        let edit = ui.put(inner, edit);
        // Keys can be typed here too.
        self.shortcut_page.writes |= edit.has_focus();
        if self.shortcut_page.search.is_empty() {
            sm(theme::muted()).within(&painter, inner.min, "Search by name or by keys", inner.width());
        }
        theme::focus(&painter, field, 8.0, edit.has_focus());
        if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.shortcut_page.search.clear();
        }
    }

    /// A heading and a card with rows below it. Gives where the next one begins.
    fn card(
        &mut self,
        ui: &mut Ui,
        row: &Row,
        top: f32,
        name: &str,
        count: usize,
        mut add: impl FnMut(&mut App, &mut Ui, usize, f32) -> f32,
    ) -> f32 {
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(row.left + 15.0, top), name);
        let frame = ui.painter().add(egui::Shape::Noop);
        let begin = top + 34.0;
        let mut y = begin;
        for place in 0..count {
            if place > 0 {
                theme::rule(ui.painter(), row.left, row.left + row.width, y, theme::border());
            }
            y = add(self, ui, place, y);
        }
        let card = Rect::from_min_max(pos2(row.left, begin), pos2(row.left + row.width, y));
        ui.painter().set(frame, egui::epaint::RectShape::filled(card, 12.0, theme::popup_card()));
        y + 28.0
    }

    /// One action. Gives where the next one begins.
    fn shortcut_row(&mut self, ui: &mut Ui, row: &Row, y: f32, action: &'static Action) -> f32 {
        let id = action.id;
        let field = field_id(ui, id);
        let has_keyboard = ui.memory(|memory| memory.has_focus(field));
        let (left, right) = (row.left + 17.0, row.left + row.width - 16.0);
        let wide = if row.below { right - left } else { BOX };
        let place = Rect::from_min_size(pos2(right - wide, y + if row.below { 38.0 } else { 10.0 }), vec2(wide, 28.0));
        let notes = self.notes_of(id);
        let notes: Vec<_> = notes
            .into_iter()
            .map(|(words, color)| (xs(color).size(12.0, 17.0).wrap(ui.painter(), &words, wide - 4.0), color))
            .collect();
        let below: f32 = notes.iter().map(|(words, _)| words.size().y + 4.0).sum();
        let bottom = place.bottom() + 10.0 + below;
        let seen = Rect::from_min_max(pos2(row.left, y - AROUND), pos2(right, bottom + AROUND));
        if !ui.is_rect_visible(seen) && !has_keyboard {
            return bottom;
        }
        let painter = ui.painter().clone();
        let changed = self.shortcuts.is_changed(id);
        let mut end = if row.below { right } else { place.left() - 12.0 };
        if changed {
            let words = xs(theme::text()).weight(500.0).lay(&painter, "Put back", 80.0);
            let size = words.size() + vec2(14.0, 8.0);
            let middle = if row.below { y + 20.0 } else { place.center().y };
            let back = Rect::from_min_size(pos2(end - size.x, middle - size.y / 2.0), size);
            let response = ui.interact(back, ui.scope_id().with(("put back", id)), Sense::click());
            let near = response.hovered() || response.has_focus();
            theme::fill(&painter, back, 6.0, if near { theme::popup_control_hover() } else { theme::popup_control() });
            painter.galley(back.min + vec2(7.0, 4.0), words, theme::text());
            let usual = usual_chords(id);
            let usual = if usual.is_empty() { "No keys".to_owned() } else { as_typed(&usual) };
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hint(format!("The usual keys: {usual}")).clicked() {
                self.forget_shortcuts(&[id]);
            }
            end = back.left() - 10.0;
        }
        let name = self.action_name(action);
        let at = pos2(left, y + if row.below { 10.0 } else { 14.0 });
        let text_id = ui.scope_id().with(("shortcut text", id));
        let used = sm(theme::text()).weight(500.0).selectable(ui, at, &name, end - left, text_id);
        let about = self.shortcuts.place(id);
        if !about.is_empty() && left + used + 60.0 < end {
            xs(theme::muted()).selectable(
                ui,
                at + vec2(used + 8.0, 2.0),
                about,
                end - left - used - 8.0,
                text_id.with("about"),
            );
        }
        self.shortcut_box(ui, place, field, id);
        let mut down = place.bottom() + 6.0;
        for (index, (words, color)) in notes.into_iter().enumerate() {
            let height = words.size().y + 4.0;
            theme::selectable(ui, pos2(place.left() + 2.0, down), words, color, text_id.with(index));
            down += height;
        }
        bottom
    }

    /// What stands below a box: why it was not saved, who else has its keys, or system/laptop conflicts.
    fn notes_of(&self, id: &str) -> Vec<(String, egui::Color32)> {
        if let Some(problem) = self.shortcut_page.problems.get(id) {
            return vec![(problem.clone(), theme::error_text())];
        }
        let chords = match self.shortcut_page.typing.get(id) {
            Some(typed) => match read(typed) {
                Ok(chords) => chords,
                Err(_) => return Vec::new(),
            },
            None => self.shortcuts.chords(id),
        };
        self.shortcut_warnings(id, &chords)
    }

    fn shortcut_box(&mut self, ui: &mut Ui, place: Rect, field: egui::Id, id: &'static str) {
        let painter = ui.painter().clone();
        theme::fill(&painter, place, 8.0, theme::popup_field());
        let now = as_typed(&self.shortcuts.chords(id));
        let mut text = self.shortcut_page.typing.get(id).cloned().unwrap_or_else(|| now.clone());
        if ui.memory(|m| m.has_focus(field)) {
            let pressed = ui.input(|i| {
                i.events.iter().find_map(|e| {
                    let egui::Event::Key { key, physical_key, modifiers, pressed: true, repeat: false, .. } = e else {
                        return None;
                    };
                    if crate::shortcuts::is_held(*key)
                        || matches!(key, Key::Enter | Key::Escape | Key::Tab)
                        || (*key == Key::A && modifiers.ctrl)
                    {
                        return None;
                    }
                    let key_name = crate::keys::names(*key, *physical_key);
                    let chord =
                        crate::keys::Chord::new(&key_name[0], [modifiers.ctrl, modifiers.shift, modifiers.alt]).usual();
                    let clear = matches!(key, Key::Backspace | Key::Delete) && modifiers.is_none();
                    Some(if clear { String::new() } else { chord.text() })
                })
            });
            if let Some(keys) = pressed {
                ui.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Key { pressed: true, .. }
                                | egui::Event::Text(_)
                                | egui::Event::Paste(_)
                                | egui::Event::Cut
                        )
                    })
                });
                text = keys;
                self.shortcut_page.problems.remove(id);
                self.shortcut_page.typing.insert(id, text.clone());
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str(&text)));
                    state.store(ui.ctx(), field);
                }
            }
        }
        let edit = egui::TextEdit::singleline(&mut text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let inner = place.shrink2(vec2(10.0, 4.0));
        let edit = ui.put(inner, edit.id(field).font(sm(theme::text()).format().font_id));
        let (name, enabled) = (format!("Keys of {id}"), ui.is_enabled());
        edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, enabled, &name));
        if text.is_empty() {
            sm(theme::muted()).within(&painter, inner.min, "No keys", inner.width());
        }
        theme::focus(&painter, place, 8.0, edit.has_focus());
        if self.shortcut_page.problems.contains_key(id) && !edit.has_focus() {
            theme::outline(&painter, place, 8.0, theme::error_text());
        }
        if edit.gained_focus() {
            edit.scroll_to_me(None);
        }
        self.shortcut_page.writes |= edit.has_focus();
        if edit.changed() {
            self.shortcut_page.problems.remove(id);
            self.shortcut_page.typing.insert(id, text.clone());
        }
        if !edit.lost_focus() {
            return;
        }
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            self.shortcut_page.typing.remove(id);
            self.shortcut_page.problems.remove(id);
        } else if self.shortcut_page.typing.contains_key(id) {
            self.save_shortcut(id, &text);
        }
    }

    /// Reads what was typed and sends it to the server, or says what is wrong with it.
    pub fn save_shortcut(&mut self, id: &'static str, text: &str) {
        let alone = self.shortcuts.is_alone(id);
        let chords = read(text).and_then(|chords| match chords.iter().find_map(|chord| chord.problem(alone)) {
            Some(problem) => Err(problem),
            None => Ok(chords),
        });
        let chords = match chords {
            Ok(chords) => chords,
            Err(problem) => {
                self.shortcut_page.typing.insert(id, text.to_owned());
                self.shortcut_page.problems.insert(id, problem);
                return;
            }
        };
        self.shortcut_page.problems.remove(id);
        if as_typed(&chords) == as_typed(&self.shortcuts.chords(id)) {
            self.shortcut_page.typing.remove(id);
            return;
        }
        // The same is on its way already.
        let asked = [(id, text.to_owned())];
        if self.topics.values().any(|it| matches!(&it.topic, Topic::Shortcuts(all) if **all == asked)) {
            return;
        }
        let rules = self.shortcuts.entries(id, &chords);
        let rules = rules.iter().map(|entry| match &*entry.when {
            "" => json!({ "key": entry.key }),
            when => json!({ "key": entry.key, "when": when }),
        });
        let changes = json!([{ "command": id, "rules": rules.collect::<Vec<_>>() }]);
        self.ask(CHANGE, json!({ "changes": changes }), Topic::Shortcuts(asked.into()));
    }

    /// The usual keys count again, because the file has no entry of these commands any more.
    pub(crate) fn forget_shortcuts(&mut self, ids: &[&'static str]) {
        let changes: Vec<Value> = ids.iter().map(|id| json!({ "command": id, "rules": [] })).collect();
        for id in ids {
            self.shortcut_page.typing.remove(id);
            self.shortcut_page.problems.remove(id);
        }
        let all = ids.iter().map(|id| (*id, String::new())).collect();
        self.ask(CHANGE, json!({ "changes": changes }), Topic::Shortcuts(all));
    }

    pub fn put_all_back(&mut self) {
        let changed = ACTIONS.iter().map(|action| action.id).filter(|id| self.shortcuts.is_changed(id));
        let changed: Vec<&'static str> = changed.collect();
        self.forget_shortcuts(&changed);
    }

    /// `asked` has the commands and what was in their boxes.
    pub fn shortcuts_saved(&mut self, asked: Vec<(&'static str, String)>, outcome: Result<Value, String>) {
        let problem = match outcome {
            Ok(now) => {
                self.learn_shortcuts(&now);
                None
            }
            Err(problem) => Some(format!("Not saved. {problem}")),
        };
        for (id, text) in asked {
            match &problem {
                Some(problem) => drop(self.shortcut_page.problems.insert(id, problem.clone())),
                // What was typed since then stays.
                None if self.shortcut_page.typing.get(id) == Some(&text) => {
                    self.shortcut_page.typing.remove(id);
                }
                None => {}
            }
        }
    }

    /// The rules of the file as the server has them now, and whether it could read them.
    pub fn learn_shortcuts(&mut self, config: &Value) {
        self.shortcuts.learn(&config["keybindings"]);
        let issues = config["issues"].as_array().into_iter().flatten();
        self.shortcut_page.broken = issues.into_iter().any(|issue| issue["kind"] == "keybindings.malformed-config");
        self.share_changed_keys();
    }
}

/// Keys that nobody can change, without a box. Gives where the next one begins.
fn fixed_row(ui: &Ui, row: &Row, y: f32, (name, keys, about): &(&str, &str, &str)) -> f32 {
    let painter = ui.painter();
    let (left, right) = (row.left + 17.0, row.left + row.width - 16.0);
    let words = sm(theme::muted()).lay(painter, &crate::keys::here(keys), 160.0);
    let end = right - words.size().x;
    let id = ui.scope_id().with(("fixed shortcut", name));
    theme::selectable(ui, pos2(end, y + 10.0), words, theme::muted(), id.with("keys"));
    let used = sm(theme::text()).weight(500.0).selectable(ui, pos2(left, y + 10.0), name, end - 12.0 - left, id);
    if left + used + 70.0 < end {
        xs(theme::muted()).selectable(
            ui,
            pos2(left + used + 8.0, y + 12.0),
            about,
            end - 20.0 - left - used,
            id.with("about"),
        );
        return y + 40.0;
    }
    xs(theme::muted()).selectable(ui, pos2(left, y + 30.0), about, end - 12.0 - left, id.with("about"));
    y + if about.is_empty() { 40.0 } else { 56.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Event, Modifiers, RawInput};

    fn draw(app: &mut App, events: Vec<Event>) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0)));
        ctx.run_ui(RawInput { screen_rect, events, ..RawInput::default() }, |ui| app.window(ui)).textures_delta.clear();
    }

    fn press(app: &mut App, key: Key, modifiers: Modifiers) {
        draw(app, vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }]);
        draw(app, vec![]);
    }

    /// The page with the keyboard in the box of the first action that is found with these words.
    fn page(search: &str) -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        crate::theme::install(&app.ctx);
        app.open_shortcut_page();
        app.shortcut_page.search = search.into();
        (0..3).for_each(|_| draw(&mut app, vec![]));
        // The list of the pages comes before.
        for _ in 0..24 {
            press(&mut app, Key::Tab, Modifiers::NONE);
            let is_box = |id: egui::Id| egui::TextEdit::load_state(&app.ctx, id).is_some();
            if app.writes_shortcut() && app.ctx.memory(|memory| memory.focused()).is_some_and(is_box) {
                let first = app.shortcuts_to_show()[0].id;
                draw(&mut app, vec![Event::Text("x".into())]);
                if app.shortcut_page.typing.contains_key(first) {
                    press(&mut app, Key::A, Modifiers::COMMAND | Modifiers::CTRL);
                    return (app, wire);
                }
                app.shortcut_page.search = search.into();
            }
        }
        panic!("no box has the keyboard");
    }

    fn asks(app: &App) -> bool {
        app.topics.values().any(|asked| matches!(asked.topic, Topic::Shortcuts(_)))
    }

    #[test]
    fn pressing_a_combination_records_it_without_running_the_command() {
        let (mut app, mut wire) = page("open the last closed");
        press(&mut app, Key::Q, Modifiers::ALT);
        assert_eq!(app.shortcut_page.typing["view.reopenClosed"], "alt+q");
        press(&mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(wire.asked(CHANGE).1["changes"][0]["rules"][0]["key"], "alt+q");
    }

    #[test]
    fn typed_keys_are_saved_and_nothing_happens_while_they_are_typed() {
        let (mut app, mut wire) = page("open the last closed");
        // The keys themselves do nothing here.
        for (key, held) in [(Key::N, Modifiers::ALT), (Key::C, Modifiers::ALT), (Key::Plus, Modifiers::CTRL)] {
            press(&mut app, key, held);
        }
        assert!(!app.idea.open && app.sheet == Some(Sheet::Settings) && app.writes_shortcut());
        draw(&mut app, vec![Event::Text("Alt Q, ctrl+shift+t".into())]);
        press(&mut app, Key::Enter, Modifiers::NONE);
        let (id, asked) = wire.asked(CHANGE);
        let rules = json!([{ "key": "alt+q" }, { "key": "ctrl+shift+t" }]);
        assert_eq!(asked, json!({ "changes": [{ "command": "view.reopenClosed", "rules": rules }] }));
        let shortcut = json!({ "key": "q", "altKey": true });
        let now = json!([{ "command": "view.reopenClosed", "shortcut": shortcut }]);
        app.finish(id, Ok(json!({ "keybindings": now, "issues": [] })));
        assert_eq!(app.shortcuts.label("view.reopenClosed"), "Alt+Q");
        assert!(app.shortcut_page.typing.is_empty() && app.shortcuts.is_changed("view.reopenClosed"));
        app.put_all_back();
        assert_eq!(wire.asked(CHANGE).1["changes"], json!([{ "command": "view.reopenClosed", "rules": [] }]));
    }

    #[test]
    fn what_is_wrong_stays_in_its_box_with_a_note() {
        let (mut app, mut wire) = page("open the last closed");
        let id = "view.reopenClosed";
        draw(&mut app, vec![Event::Text("ctrl+q alt+q".into())]);
        press(&mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(app.shortcut_page.problems[id], "Put a comma between two shortcuts.");
        assert_eq!(app.shortcut_page.typing[id], "ctrl+q alt+q");
        for wrong in ["q", "ctrl+c", "alt+f4", "ctrl+nothing"] {
            app.save_shortcut(id, wrong);
            assert!(app.shortcut_page.problems.contains_key(id), "{wrong}");
        }
        assert!(!asks(&app));
        // On the usage page a letter is enough.
        app.save_shortcut("usage.cost", "k");
        assert!(!app.shortcut_page.problems.contains_key("usage.cost"));
        // The server refuses it, and nothing that was typed is lost.
        let (asked, _) = wire.asked(CHANGE);
        app.finish(asked, Err("No.".into()));
        assert_eq!(app.shortcut_page.problems["usage.cost"], "Not saved. No.");
    }

    #[test]
    fn escape_leaves_a_box_as_it_was_and_only_then_the_page() {
        let (mut app, _wire) = page("open the last closed");
        draw(&mut app, vec![Event::Text("alt+q".into())]);
        press(&mut app, Key::Escape, Modifiers::NONE);
        assert!(app.sheet.is_some() && app.shortcut_page.typing.is_empty() && !app.writes_shortcut());
        press(&mut app, Key::Escape, Modifiers::NONE);
        assert_eq!(app.sheet, None);
        assert!(!asks(&app));
    }

    #[test]
    fn actions_are_found_by_name_and_by_keys() {
        let (mut app, _wire) = fake::window();
        let mut found = |words: &str| -> Vec<&str> {
            app.shortcut_page.search = words.into();
            app.shortcuts_to_show().into_iter().map(|action| action.id).collect()
        };
        assert_eq!(found("Ctrl Shift S"), ["thread.settle"]);
        assert_eq!(found("alt+1"), ["thread.first.done"]);
        assert!(found("archive").contains(&"thread.settle"));
        assert!(found("delete").contains(&"thread.delete"));
        assert_eq!(found("").len(), ACTIONS.len());
        assert_eq!(found("nothing like that"), [""; 0]);
    }
}
