//! The order of the accounts: where chats go on when an account has nothing left. As `AccountPriorityRow.tsx`.

use crate::app::App;
use crate::bar::{icon_control, square};
use crate::composer::button;
use crate::model::ModelSelection;
use crate::motion;
use crate::order::{Act, Drawn, One, Page};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

const ABOUT: &str = "The order in which your accounts are listed here and on the usage page. It is only for the eye: chats never move to another account by themselves. Drag the provider you like best to the top, and the accounts inside it into their order.";

/// A button that opens a list, ending at `right`.
fn opener(ui: &Ui, right: f32, top: f32, name: &str, words: &str, mark: f32) -> (Response, Rect) {
    let words = sm(theme::text()).weight(500.0).lay(ui.painter(), words, 150.0);
    let place =
        Rect::from_min_size(pos2(right - words.size().x - 22.0 - mark, top), vec2(words.size().x + 22.0 + mark, 28.0));
    let response = ui.interact(place, ui.scope_id().with(("opens", name)), Sense::click());
    crate::key::plain(ui, &response, place, 9.0);
    ui.painter().galley(place.min + vec2(11.0 + mark, 4.0), words, theme::text());
    (response.on_hover_cursor(egui::CursorIcon::PointingHand), place)
}

/// One line of such a list.
fn line(ui: &mut Ui, words: &str, chosen: bool) -> bool {
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let response = crate::keyboard::line(ui, response);
    crate::keyboard::named(ui, &response, words);
    theme::row(ui.painter(), row, 8.0, chosen || response.hovered());
    sm(theme::text()).within(ui.painter(), row.min + vec2(8.0, 4.0), words, row.width() - 36.0);
    if chosen {
        icons::CHECK.at(ui.painter(), pos2(row.right() - 22.0, row.top() + 7.0), 14.0, theme::popup_row_icon());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// The models of the account to choose from. Gives the chosen one.
    fn models_menu(&self, ui: &mut Ui, now: &ModelSelection) -> Option<ModelSelection> {
        let mut chosen = None;
        let id = &now.instance_id;
        ui.set_width(260.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let now_slug = self.canonical_model(now);
        egui::ScrollArea::vertical().id_salt("models").max_height(320.0).show(ui, |ui| {
            for model in self.config.provider(id).and_then(|it| it["models"].as_array()).into_iter().flatten() {
                let slug = model["slug"].as_str().unwrap_or_default();
                let is_now = now_slug == slug;
                let old = model["isLegacy"] == true && !self.is_favorite_model(id, slug);
                if !is_now && (old || self.is_hidden_model(id, slug)) {
                    continue;
                }
                if line(ui, model["name"].as_str().unwrap_or(slug), is_now) {
                    chosen = Some(ModelSelection { instance_id: id.clone(), model: slug.to_owned(), options: None });
                    ui.close();
                }
            }
        });
        chosen
    }

    /// The card "Usage limits". Gives where it ends.
    pub fn priority_card(&mut self, ui: &mut Ui, left: f32, width: f32, top: f32) -> f32 {
        let painter = ui.painter().clone();
        sm(theme::text()).size(16.0, 24.0).weight(600.0).label(ui, pos2(left + 15.0, top), "Usage limits");
        let card = Rect::from_min_size(pos2(left, top + 36.0), vec2(width, 0.0));
        let frame = painter.add(egui::Shape::Noop);
        sm(theme::text()).weight(500.0).label(ui, pos2(left + 17.0, card.top() + 12.0), "Account priority");
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, ABOUT, width - 34.0);
        let mut y = card.top() + 35.0 + words.size().y;
        theme::label(ui, pos2(left + 17.0, card.top() + 35.0), words, theme::muted());
        // The text above says the rest already.
        let id = egui::Id::unique("nobody is in the order");
        let shown = motion::toward(ui.ctx(), id, f32::from(u8::from(self.is_order_empty())), motion::FOLD);
        if shown > 0.0 {
            let look = xs(tint(theme::muted(), shown)).size(12.0, 18.0);
            look.fit(ui, pos2(left + 17.0, y + 4.0), crate::order::NOBODY, width - 34.0);
        }
        y += 12.0 + 22.0 * shown;
        painter.set(frame, egui::epaint::RectShape::filled(card.with_max_y(y), 12.0, theme::popup_card()));
        // Each provider is a box of its own below it.
        self.order_list(ui, Page::Settings, left, width, y + 8.0)
    }

    /// An account in it, with the model and the effort that it takes over with.
    pub fn priority_row(&mut self, ui: &mut Ui, row: Rect, one: &One, number: Option<usize>) -> Drawn {
        let painter = ui.painter().clone();
        let id = &one.id;
        let line = row.top();
        let mut drawn = Drawn::default();
        let mut end = row.right() - 8.0;
        let name = self.config.account_name(id);
        if let Some(number) = number {
            xs(theme::muted()).at(&painter, pos2(row.left() + 28.0, line + 8.0), &number.to_string());
        }
        end -= self.order_button(ui, pos2(end, line + 4.0), one, &mut drawn);
        if self.config.provider(id).is_none() {
            let words = xs(theme::muted()).lay(&painter, "Account not found", 140.0);
            end -= words.size().x + 6.0;
            theme::label(ui, pos2(end, line + 8.0), words, theme::muted());
        } else if let Some(choice) = &one.choice {
            let (left, chosen) = self.priority_choices(ui, end, line + 2.0, &one.key, choice, &mut drawn.buttons);
            end = left;
            drawn.act = drawn.act.or(chosen.map(Act::Choose));
        }
        let left = row.left() + 46.0;
        sm(theme::text()).fit(ui, pos2(left, line + 6.0), &name, end - left - 8.0);
        drawn
    }

    /// Takes an account into the order, or out of it. Gives how wide it is.
    pub fn order_button(&self, ui: &Ui, right_top: egui::Pos2, one: &One, drawn: &mut Drawn) -> f32 {
        if one.choice.is_some() {
            let spot = square(right_top.x - 24.0, right_top.y, 24.0);
            let words = format!("Take {} out of the order", self.config.account_name(&one.id));
            let cross = icon_control(ui, spot, &format!("{words} ({})", one.key), icons::X, 14.0, theme::muted());
            if cross.on_hover_text(words).clicked() {
                drawn.act = Some(Act::Remove);
            }
            drawn.buttons.push(spot);
            30.0
        } else if self.can_take_over(&one.id) {
            let spot = Rect::from_min_size(pos2(right_top.x - 48.0, right_top.y), vec2(48.0, 24.0));
            if button(ui, spot, "Add", &format!("Add {} to the order", one.key), false).clicked() {
                drawn.act = Some(Act::Add);
            }
            drawn.buttons.push(spot);
            54.0
        } else {
            0.0
        }
    }

    /// The model and the effort of an account, ending at `end`. Gives where they begin, and what was chosen.
    fn priority_choices(
        &self,
        ui: &mut Ui,
        mut end: f32,
        line: f32,
        key: &str,
        one: &ModelSelection,
        buttons: &mut Vec<Rect>,
    ) -> (f32, Option<ModelSelection>) {
        let painter = ui.painter().clone();
        let id = &one.instance_id;
        let mut out = None;
        if let Some(option) = self.choices(one).first().map(|option| (*option).clone()) {
            let now = Self::chosen_option(one, &option);
            let words = self.effort_name(one).unwrap_or_default();
            let (response, spot) = opener(ui, end, line, &format!("effort of {key}"), &words, 20.0);
            icons::GAUGE.at(&painter, spot.min + vec2(9.0, 6.0), 16.0, theme::muted());
            buttons.push(spot);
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
                let model = self.canonical_model(one);
                out = Some(ModelSelection { model, options: Some(options.into()), ..one.clone() });
            }
        }
        let words = self.model_name(one);
        let words = words.trim_start_matches("Claude ").trim_start_matches("GPT-");
        let (response, spot) = opener(ui, end, line, &format!("model of {key}"), words, 20.0);
        self.provider_mark(&painter, spot.left_center() + vec2(18.0, 0.0), 16.0, id, false);
        buttons.push(spot);
        let menu = egui::Popup::menu(&response).frame(crate::title_menu::frame());
        if let Some(chosen) = menu.show(|ui| self.models_menu(ui, one)).and_then(|it| it.inner)
            && chosen.model != one.model
        {
            out = Some(chosen);
        }
        (spot.left() - 6.0, out)
    }

    /// The button at the end of the settings of an account that takes them back, or takes the account away.
    pub fn removes_account(&self, id: &str) -> bool {
        id != "antigravity" && !crate::new_account::AGENTS.iter().any(|(driver, _)| *driver == id)
    }
}
