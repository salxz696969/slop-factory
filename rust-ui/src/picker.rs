//! The accounts of one provider in the list of models: whose each one is, how much of it is used, and in which order
//! they stand there. That order is only for the eye: which account takes over from which is in `order.rs`.

use crate::app::App;
use crate::limits::{Reading, color_in_popup};
use crate::model::ModelSelection;
use crate::motion::{self, FOLD};
use crate::order::slot_at;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, CursorIcon, Id, Key, Modifiers, PointerButton, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// An account with the room below it.
const ROW: f32 = 60.0;

#[derive(Default)]
pub struct Picker {
    /// The models lie open over the accounts.
    pub open: bool,
    /// A provider with the model that was chosen for it, until its account is chosen too.
    pub picked: Option<(String, String)>,
    /// The accounts get the keyboard in the next picture.
    pub to_accounts: bool,
    /// The account that is dragged, and where in it the mouse took it.
    held: Option<(String, f32)>,
}

/// How an account is drawn.
struct Look {
    chosen: bool,
    held: bool,
    /// There are others, so it can be dragged.
    sorts: bool,
    focus: bool,
}

/// Accounts that were never dragged stay behind the others, as they came.
fn sort(ids: &mut [String], order: &[String]) {
    ids.sort_by_key(|id| order.iter().position(|known| known == id).unwrap_or(usize::MAX));
}

/// The whole order once these accounts stand like this. Those of other providers keep theirs.
fn placed(order: &[String], ids: &[String]) -> Vec<String> {
    order.iter().filter(|id| !ids.contains(id)).chain(ids).cloned().collect()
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

    /// The accounts of a provider as the person sorted them.
    pub fn accounts_of(&self, driver: &str) -> Vec<String> {
        let on = |provider: &&Value| provider["enabled"] == true && provider["driver"] == driver;
        let ids = self.config.providers.iter().filter(on).filter_map(|provider| provider["instanceId"].as_str());
        let mut ids: Vec<String> = ids.map(str::to_owned).collect();
        sort(&mut ids, &self.stored.account_order);
        ids
    }

    pub fn email_of(&self, id: &str) -> Option<String> {
        let email = self.config.provider(id)?["auth"]["email"].as_str()?.trim();
        (!email.is_empty()).then(|| email.to_owned())
    }

    /// The model at the top of a provider: the one just picked there, the chosen one, or the usual one.
    pub fn picked_model(&self, driver: &str, accounts: &[String], choice: &ModelSelection) -> String {
        let picked = self.composer.picker.picked.as_ref().filter(|(known, _)| known == driver);
        if let Some((_, slug)) = picked {
            return slug.clone();
        }
        if accounts.contains(&choice.instance_id) {
            return self.canonical_model(choice);
        }
        accounts.iter().find_map(|id| self.usual_model(id)).map(|usual| usual.model).unwrap_or_default()
    }

    fn row_height(&self, id: &str, model: &str) -> f32 {
        let wanted = ModelSelection { instance_id: id.to_owned(), model: model.to_owned(), options: None };
        if self.model_entry(&wanted).is_none() {
            return ROW;
        }
        let groups = self.groups_of(id);
        if groups.len() > 1 { ROW + (groups.len() - 1) as f32 * 20.0 } else { ROW }
    }

    /// Puts the dragged account where the mouse has it. Gives it with its top.
    fn follow_account(&mut self, ui: &Ui, top: f32, ids: &mut Vec<String>, model: &str) -> Option<(String, f32)> {
        let (id, grab) = self.composer.picker.held.clone()?;
        let stops = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mouse = ui.input(|input| input.pointer.interact_pos()).filter(|_| !stops);
        let (Some(mouse), Some(from)) = (mouse, ids.iter().position(|known| *known == id)) else {
            self.composer.picker.held = None;
            return None;
        };
        ids.remove(from);
        let others: Vec<f32> = ids.iter().map(|other| self.row_height(other, model)).collect();
        let total: f32 = others.iter().sum();
        let at = (mouse.y - grab - top).clamp(0.0, total);
        let to = slot_at(&others, at);
        ids.insert(to, id.clone());
        if !ui.input(|input| input.pointer.primary_down()) {
            self.composer.picker.held = None;
            if to != from {
                self.stored.account_order = placed(&self.stored.account_order, ids);
            }
        }
        Some((id, at))
    }

    /// The accounts of a provider. Gives the one that was chosen, and whether a key chose it.
    pub fn account_list(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        driver: &str,
        model: &str,
        chosen: &str,
    ) -> Option<(String, bool)> {
        let mut ids = self.accounts_of(driver);
        let sorts = ids.len() > 1;
        let title = if sorts { "Accounts" } else { "Account" };
        xs(MUTED).weight(500.0).at(ui.painter(), area.min + vec2(4.0, 0.0), title);
        if sorts {
            let words = xs(MUTED).lay(ui.painter(), "Drag to sort", 100.0);
            ui.painter().galley(pos2(area.right() - 4.0 - words.size().x, area.top()), words, MUTED);
        }
        let focus = std::mem::take(&mut self.composer.picker.to_accounts);
        let mut out = None;
        let list = Rect::from_min_max(area.min + vec2(-4.0, 24.0), area.max + vec2(4.0, 0.0));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt(("accounts", driver)).auto_shrink(false).show(&mut inside, |ui| {
            let total: f32 = ids.iter().map(|id| self.row_height(id, model)).sum();
            let (all, _) = ui.allocate_exact_size(vec2(list.width(), total), Sense::hover());
            let held = self.follow_account(ui, all.top(), &mut ids, model);
            let heights: Vec<f32> = ids.iter().map(|id| self.row_height(id, model)).collect();
            let mut tops = Vec::with_capacity(ids.len());
            let mut cursor = 0.0;
            for height in &heights {
                tops.push(cursor);
                cursor += *height;
            }
            let first = ids.iter().position(|id| id == chosen).unwrap_or(0);
            let is_held = |id: &str| held.as_ref().is_some_and(|(known, _)| known == id);
            // What is dragged lies over the others.
            let mut places: Vec<usize> = (0..ids.len()).collect();
            places.sort_by_key(|place| is_held(&ids[*place]));
            for place in places {
                let id = &ids[place];
                let moving = Id::unique(("account in the list of models", id));
                let top = match &held {
                    Some((known, top)) if known == id => motion::hold(ui.ctx(), moving, *top),
                    _ => motion::toward(ui.ctx(), moving, tops[place], FOLD),
                };
                let row = Rect::from_min_size(all.min + vec2(0.0, top), vec2(all.width(), heights[place] - 2.0));
                let look = Look { chosen: id == chosen, held: is_held(id), sorts, focus: focus && place == first };
                if let Some(by_key) = self.account_row(ui, row, id, model, &look) {
                    out = Some((id.clone(), by_key));
                }
            }
        });
        out
    }

    /// One account with its email and its limits. Gives whether a key chose it, when it was chosen.
    fn account_row(&mut self, ui: &mut Ui, row: Rect, id: &str, model: &str, look: &Look) -> Option<bool> {
        let wanted = ModelSelection { instance_id: id.to_owned(), model: model.to_owned(), options: None };
        let has_model = self.model_entry(&wanted).is_some();
        let sense = if look.sorts { Sense::click_and_drag() } else { Sense::click() };
        let response = ui.interact(row, ui.scope_id().with(("account", id)), sense);
        let response = crate::keyboard::line(ui, response);
        let account = self.config.account_name(id);
        let name = self.email_of(id).unwrap_or_else(|| account.clone());
        crate::keyboard::named(ui, &response, &name);
        if look.focus {
            response.request_focus();
        }
        if look.sorts
            && response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|input| input.pointer.press_origin())
        {
            self.composer.picker.held = Some((id.to_owned(), start.y - row.top()));
            ui.ctx().request_repaint();
        }

        let mut painter = ui.painter().clone();
        let lit = !look.held && (look.chosen || response.hovered());
        if look.held {
            theme::float_in(&painter, row, 8.0, theme::POPUP_CONTROL, theme::POPUP_LINE);
        } else {
            theme::row(&painter, row, 8.0, lit);
        }
        if response.has_focus() {
            theme::outline(&painter, row, 8.0, theme::PRIMARY);
        }
        let small = theme::row_small(lit);
        if look.sorts {
            let color = tint(MUTED, if response.hovered() || look.held { 1.0 } else { 0.45 });
            icons::GRIP_VERTICAL.draw(&painter, pos2(row.left() + 14.0, row.center().y), 14.0, color);
        }
        if !has_model {
            painter.multiply_opacity(0.55);
        }
        let left = row.left() + if look.sorts { 32.0 } else { 12.0 };
        let mut end = row.right() - 12.0;
        if look.chosen {
            icons::CHECK.at(&painter, pos2(end - 14.0, row.top() + 11.0), 14.0, theme::POPUP_ROW_ICON);
            end -= 22.0;
        }
        let plan = self.config.provider(id).and_then(|provider| provider["auth"]["label"].as_str()).unwrap_or_default();
        let plan = plan.trim_end_matches(" Subscription").trim_start_matches("Claude ").trim_start_matches("ChatGPT ");
        let plan = xs(small).lay(&painter, plan, 90.0);
        end -= plan.size().x;
        painter.galley(pos2(end, row.top() + 10.0), plan, MUTED);
        sm(TEXT).within(&painter, pos2(left, row.top() + 8.0), &name, end - 8.0 - left);

        let groups = self.groups_of(id);
        let line = Rect::from_min_max(pos2(left, row.top() + 32.0), pos2(row.right() - 12.0, row.top() + 48.0));
        if !has_model {
            xs(small).within(&painter, line.min, "This account does not have this model.", line.width());
        } else if groups.is_empty() {
            xs(small).within(&painter, line.min, &self.no_limits(id), line.width());
        } else if groups.len() == 1 && groups[0].name.is_none() {
            let readings = &groups[0].readings;
            let full = readings.iter().rev().find(|reading| reading.used >= 100.0);
            if let Some(full) = full {
                xs(theme::ERROR_TEXT).within(&painter, line.min, &used_up(full), line.width());
            } else {
                bars(&painter, line, readings, small);
            }
        } else {
            let label_width = 72.0_f32.min(line.width() * 0.32);
            for (index, group) in groups.iter().enumerate() {
                let y = row.top() + 32.0 + index as f32 * 20.0;
                let group_line = Rect::from_min_max(pos2(left, y), pos2(row.right() - 12.0, y + 16.0));
                let bars_line = if let Some(short) = group.short() {
                    xs(small).within(&painter, group_line.min, short, label_width);
                    Rect::from_min_max(pos2(left + label_width + 6.0, y), group_line.max)
                } else {
                    group_line
                };
                let full = group.readings.iter().rev().find(|reading| reading.used >= 100.0);
                if let Some(full) = full {
                    xs(theme::ERROR_TEXT).within(&painter, bars_line.min, &used_up(full), bars_line.width());
                } else {
                    bars(&painter, bars_line, &group.readings, small);
                }
            }
        }

        let by_key = !response.clicked_by(PointerButton::Primary);
        let clicked = response.clicked() && has_model;
        if look.held {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else {
            let resets = groups.iter().flat_map(|group| {
                let prefix = group.short().map(|short| format!("{short} · ")).unwrap_or_default();
                group.readings.iter().filter_map(move |reading| {
                    let left = reading.left.as_ref()?;
                    Some(format!("\n{prefix}{}: {:.0}% used, resets in {left}", reading.short(), reading.used))
                })
            });
            let about = account + &resets.collect::<String>();
            // With the keyboard it would lie over the next account, and with the models open over them.
            if response.contains_pointer() && !self.composer.picker.open {
                response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(about);
            }
        }
        clicked.then_some(by_key)
    }
}

fn used_up(reading: &Reading) -> String {
    reading.left.as_ref().map_or("Used up".to_owned(), |left| format!("Used up, resets in {left}"))
}

/// How much of each limit is used, beside each other.
fn bars(painter: &egui::Painter, line: Rect, readings: &[Reading], small: egui::Color32) {
    const GAP: f32 = 14.0;
    let count = readings.len() as f32;
    let wide = (line.width() - GAP * (count - 1.0)) / count;
    for (place, reading) in readings.iter().enumerate() {
        let left = line.left() + place as f32 * (wide + GAP);
        let from = left + xs(small).within(painter, pos2(left, line.top()), reading.short(), wide * 0.4) + 6.0;
        let number = xs(TEXT).weight(500.0).lay(painter, &format!("{:.0}%", reading.used), 40.0);
        painter.galley(pos2(left + wide - number.size().x, line.top()), number, TEXT);
        let track = Rect::from_min_max(pos2(from, line.top() + 6.0), pos2(left + wide - 34.0, line.top() + 10.0));
        if track.width() > 2.0 {
            theme::fill(painter, track, 2.0, tint(TEXT, 0.12));
            let used = track.with_max_x(track.left() + track.width() * reading.used / 100.0);
            theme::fill(painter, used, 2.0, color_in_popup(reading.used));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::{Event, Pos2, RawInput};
    use serde_json::json;

    fn ids(words: &str) -> Vec<String> {
        words.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_new_account_comes_last_and_other_providers_keep_their_order() {
        let mut all = ids("new a b");
        sort(&mut all, &ids("b x a"));
        assert_eq!(all, ids("b a new"));
        assert_eq!(placed(&ids("b x a"), &ids("a new b")), ids("x a new b"));
    }

    fn draw(app: &mut App, time: &mut f64, events: Vec<Event>) -> Option<(String, bool)> {
        let ctx = app.ctx.clone();
        *time += 0.3;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0)));
        let input = RawInput { screen_rect, time: Some(*time), events, ..RawInput::default() };
        let mut chosen = None;
        ctx.run_ui(input, |ui| {
            theme::install(ui.ctx());
            let area = Rect::from_min_size(pos2(10.0, 0.0), vec2(330.0, 300.0));
            chosen = app.account_list(ui, area, "codex", "m", "a").or(chosen.take());
        })
        .textures_delta
        .clear();
        chosen
    }

    #[test]
    fn accounts_are_chosen_with_a_click_and_sorted_with_a_drag() {
        let (mut app, mut wire) = fake::window();
        let provider = |id: &str, models: Value| {
            json!({ "instanceId": id, "driver": "codex", "enabled": true, "models": models,
                "auth": { "email": format!("{id}@example.com") } })
        };
        let model = json!([{ "slug": "m", "name": "M" }]);
        app.config.providers = vec![provider("a", model.clone()), provider("b", model), provider("c", json!([]))];
        let button = |y: f32, pressed: bool| Event::PointerButton {
            pos: pos2(200.0, y),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let to = |y: f32| Event::PointerMoved(pos2(200.0, y));
        let mut time = 0.0;
        // `a` stands from 24, `b` from 84 and `c`, which does not have the model, from 144.
        for (y, wanted) in [(110.0, Some(("b".to_owned(), false))), (170.0, None)] {
            draw(&mut app, &mut time, vec![]);
            draw(&mut app, &mut time, vec![to(y)]);
            draw(&mut app, &mut time, vec![button(y, true)]);
            assert_eq!(draw(&mut app, &mut time, vec![button(y, false)]), wanted);
        }
        assert!(app.stored.account_order.is_empty());

        draw(&mut app, &mut time, vec![to(110.0)]);
        draw(&mut app, &mut time, vec![button(110.0, true)]);
        draw(&mut app, &mut time, vec![to(100.0)]);
        draw(&mut app, &mut time, vec![to(40.0)]);
        assert_eq!(draw(&mut app, &mut time, vec![button(40.0, false)]), None, "a drag chooses nothing");
        assert_eq!(app.accounts_of("codex"), ids("b a c"));
        // Chats do not begin to move to other accounts because of it.
        assert!(!wire.has_asked("", "") && wire.open.iter().all(|(_, tag, _)| *tag != "server.updateSettings"));
    }
}
