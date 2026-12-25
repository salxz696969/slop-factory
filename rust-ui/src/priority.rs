//! The order of the accounts: where chats go on when an account has nothing left. As `AccountPriorityRow.tsx`.

use crate::app::App;
use crate::bar::{icon_button, square};
use crate::model::ModelSelection;
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

const ABOUT: &str = "When an account has 5% usage left or runs out, its chats move to the first account here that still has some. New chats skip those accounts.";

fn list(settings: &Value) -> Vec<ModelSelection> {
    let all = settings["accountPriority"].as_array().into_iter().flatten();
    all.filter_map(|one| serde_json::from_value(one.clone()).ok()).collect()
}

/// A button that opens a list, ending at `right`.
fn opener(ui: &Ui, right: f32, top: f32, name: &str, words: &str, mark: f32) -> (Response, Rect) {
    let words = sm(TEXT).weight(500.0).lay(ui.painter(), words, 150.0);
    let place =
        Rect::from_min_size(pos2(right - words.size().x - 22.0 - mark, top), vec2(words.size().x + 22.0 + mark, 28.0));
    let response = ui.interact(place, ui.scope_id().with(("opens", name)), Sense::click());
    theme::fill(ui.painter(), place, 8.0, tint(rgb(0x2c2c3b), if response.hovered() { 0.8 } else { 0.32 }));
    theme::outline(ui.painter(), place, 8.0, theme::INPUT);
    crate::keyboard::ring(ui.painter(), &response, 8.0);
    ui.painter().galley(place.min + vec2(11.0 + mark, 4.0), words, TEXT);
    (response.on_hover_cursor(egui::CursorIcon::PointingHand), place)
}

/// One line of such a list.
fn line(ui: &mut Ui, words: &str, chosen: bool) -> bool {
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, words);
    if response.hovered() {
        theme::fill(ui.painter(), row, 4.0, tint(TEXT, 0.09));
    }
    sm(TEXT).within(ui.painter(), row.min + vec2(8.0, 4.0), words, row.width() - 36.0);
    if chosen {
        icons::CHECK.at(ui.painter(), pos2(row.right() - 22.0, row.top() + 7.0), 14.0, TEXT);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// The models of these accounts to choose from. Gives the chosen one.
    fn models_menu(&self, ui: &mut Ui, accounts: &[String], now: Option<&ModelSelection>) -> Option<ModelSelection> {
        let mut chosen = None;
        ui.set_width(260.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("models").max_height(320.0).show(ui, |ui| {
            for id in accounts {
                if accounts.len() > 1 {
                    crate::bar::menu_label(ui, &self.config.account_name(id));
                }
                for model in self.config.provider(id).and_then(|it| it["models"].as_array()).into_iter().flatten() {
                    let slug = model["slug"].as_str().unwrap_or_default();
                    let is_now = now.is_some_and(|now| now.instance_id == *id && now.model == slug);
                    let old = model["isLegacy"] == true && !self.is_favorite_model(id, slug);
                    if !is_now && (old || self.is_hidden_model(id, slug)) {
                        continue;
                    }
                    if line(ui, model["name"].as_str().unwrap_or(slug), is_now) {
                        let same = now.filter(|_| is_now).cloned();
                        chosen = Some(same.unwrap_or(ModelSelection {
                            instance_id: id.clone(),
                            model: slug.to_owned(),
                            options: None,
                        }));
                        ui.close();
                    }
                }
            }
        });
        chosen
    }

    fn save_priority(&mut self, list: &[ModelSelection]) {
        // Shown at once, and again as the server says it.
        self.config.settings["accountPriority"] = json!(list);
        self.change_settings(json!({ "accountPriority": list }));
    }

    /// The card "Usage limits". Gives where it ends.
    pub fn priority_card(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        sm(TEXT).size(16.0, 24.0).weight(600.0).at(&painter, pos2(left + 15.0, top), "Usage limits");
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 0.0));
        let frame = [painter.add(egui::Shape::Noop), painter.add(egui::Shape::Noop)];
        let right = card.right() - 16.0;
        let words = xs(MUTED).size(12.0, 18.0).wrap(&painter, ABOUT, width - 170.0);
        sm(TEXT).weight(500.0).at(&painter, pos2(left + 17.0, card.top() + 12.0), "Account priority");
        let mut y = card.top() + 48.0 + words.size().y;
        let middle = (card.top() + y) / 2.0;
        painter.galley(pos2(left + 17.0, card.top() + 35.0), words, MUTED);

        let mut all = list(&self.config.settings);
        let mut changed = false;
        let free: Vec<String> = self
            .config
            .providers
            .iter()
            .filter(|it| it["enabled"] == true && it["installed"] == true)
            .filter(|it| it["models"].as_array().is_some_and(|models| !models.is_empty()))
            .filter_map(|it| it["instanceId"].as_str())
            .filter(|id| all.iter().all(|one| one.instance_id != *id))
            .map(str::to_owned)
            .collect();
        if !free.is_empty() {
            let (response, _) = opener(ui, right, middle - 14.0, "Add account to priority list", "Add account", 0.0);
            let menu =
                egui::Popup::menu(&response).frame(crate::title_menu::frame()).align(egui::RectAlign::BOTTOM_END);
            if let Some(chosen) = menu.show(|ui| self.models_menu(ui, &free, None)).and_then(|shown| shown.inner) {
                all.push(chosen);
                changed = true;
            }
        }
        let count = all.len();
        let mut step = None;
        for (place, one) in all.clone().into_iter().enumerate() {
            let id = &one.instance_id;
            let known = self.config.provider(id).is_some();
            let name = self.config.account_name(id);
            let line = y + place as f32 * 32.0;
            xs(MUTED).at(&painter, pos2(left + 17.0, line + 6.0), &(place + 1).to_string());
            let mut end = right;
            for (icon, words, on, what) in [
                (icons::X, "Remove", true, 0),
                (icons::ARROW_DOWN, "Move down", place + 1 < count, 1),
                (icons::ARROW_UP, "Move up", place > 0, -1),
            ] {
                let color = if on { MUTED } else { tint(MUTED, 0.4) };
                let spot = square(end - 24.0, line + 2.0, 24.0);
                if icon_button(ui, spot, &format!("{words} {id} in the order"), icon, 14.0, color).clicked() && on {
                    step = Some((place, what));
                }
                end -= 26.0;
            }
            end -= 6.0;
            if known {
                if let Some(option) = self.choices(&one).first().map(|option| (*option).clone()) {
                    let now = Self::chosen_option(&one, &option);
                    let words = self.effort_name(&one).unwrap_or_default();
                    let (response, spot) = opener(ui, end, line, &format!("effort of {id}"), &words, 20.0);
                    icons::GAUGE.at(&painter, spot.min + vec2(9.0, 6.0), 16.0, MUTED);
                    end = spot.left() - 6.0;
                    let mut chosen = None;
                    egui::Popup::menu(&response).frame(crate::title_menu::frame()).show(|ui| {
                        ui.set_width(180.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for value in option["options"].as_array().into_iter().flatten() {
                            let value_id = value["id"].as_str().unwrap_or_default();
                            // Some are words in a message and no setting.
                            if option["promptInjectedValues"].as_array().is_some_and(|it| it.contains(&value["id"])) {
                                continue;
                            }
                            let is_now = now.as_deref() == Some(value_id);
                            if self::line(ui, value["label"].as_str().unwrap_or(value_id), is_now) {
                                chosen = Some(value_id.to_owned());
                                ui.close();
                            }
                        }
                    });
                    if let Some(chosen) = chosen {
                        let mut options = one.options.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
                        options.retain(|one| one["id"] != option["id"]);
                        options.push(json!({ "id": option["id"], "value": chosen }));
                        all[place].options = Some(options.into());
                        changed = true;
                    }
                }
                let words = self.model_name(&one);
                let words = words.trim_start_matches("Claude ").trim_start_matches("GPT-");
                let (response, spot) = opener(ui, end, line, &format!("model of {id}"), words, 20.0);
                self.provider_mark(&painter, spot.left_center() + vec2(18.0, 0.0), 16.0, id, false);
                end = spot.left() - 6.0;
                let menu = egui::Popup::menu(&response).frame(crate::title_menu::frame());
                let own = std::slice::from_ref(id);
                if let Some(chosen) = menu.show(|ui| self.models_menu(ui, own, Some(&one))).and_then(|it| it.inner)
                    && chosen.model != one.model
                {
                    all[place] = chosen;
                    changed = true;
                }
            } else {
                let words = xs(MUTED).lay(&painter, "Account not found", 140.0);
                end -= words.size().x + 6.0;
                painter.galley(pos2(end, line + 6.0), words, MUTED);
            }
            sm(TEXT).within(&painter, pos2(left + 41.0, line + 4.0), &name, end - left - 50.0);
        }
        match step {
            Some((place, 0)) => drop(all.remove(place)),
            Some((place, 1)) => all.swap(place, place + 1),
            Some((place, _)) => all.swap(place, place - 1),
            None => {}
        }
        if changed || step.is_some() {
            self.save_priority(&all);
        }
        if count > 0 {
            y += count as f32 * 32.0 + 4.0;
            // The Rust server keeps the order, but does not move chats yet.
            if self.inside.is_some() {
                let words = "The server in this program keeps this order, but does not move chats by it yet.";
                xs(theme::WARNING).within(&painter, pos2(left + 17.0, y + 2.0), words, width - 34.0);
                y += 24.0;
            }
        }
        let card = card.with_max_y(y);
        painter.set(frame[0], egui::epaint::RectShape::filled(card, 12.0, tint(theme::SURFACE, 0.4)));
        let edge = egui::Stroke::new(1.0, tint(rgb(0x1c1c2a), 0.6));
        painter.set(frame[1], egui::epaint::RectShape::stroke(card, 12.0, edge, egui::StrokeKind::Inside));
        y
    }

    /// The button at the end of the settings of an account that takes them back, or takes the account away.
    pub fn removes_account(&self, id: &str) -> bool {
        !crate::new_account::AGENTS.iter().any(|(driver, _)| *driver == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    #[test]
    fn the_order_is_kept_with_models_and_options() {
        let (mut app, mut wire) = fake::window();
        let order = json!([
            { "instanceId": "codex", "model": "a", "options": [{ "id": "effort", "value": "high" }] },
            { "instanceId": "gone", "model": "b" },
        ]);
        app.config.settings = json!({ "accountPriority": order });
        let mut all = list(&app.config.settings);
        all.swap(0, 1);
        app.save_priority(&all);
        let (_, payload) = wire.asked("server.updateSettings");
        assert_eq!(payload["patch"]["accountPriority"], json!([order[1], order[0]]));
        assert_eq!(list(&app.config.settings)[0].instance_id, "gone");
    }
}
