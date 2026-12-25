//! The settings: the accounts of the agents, how each is started, and which models are offered.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::composer::{brand, button};
use crate::pages::switch;
use crate::theme::{self, MUTED, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};

/// A setting with its words and what counts while it is empty.
struct Field {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    usual: &'static str,
}

const fn field(name: &'static str, title: &'static str, about: &'static str, usual: &'static str) -> Field {
    Field { name, title, about, usual }
}

const CLAUDE: &[Field] = &[
    field("binaryPath", "Binary path", "Path to the Claude binary used by this instance.", "claude"),
    field("homePath", "Claude HOME path", "Folder with the sign-in and settings of this account.", "~"),
    field("launchArgs", "Launch arguments", "Additional CLI arguments passed on session start.", ""),
];
const CODEX: &[Field] = &[
    field("binaryPath", "Binary path", "Path to the Codex binary used by this instance.", "codex"),
    field("homePath", "CODEX_HOME path", "Custom Codex home and config directory.", "~/.codex"),
    field(
        "launchArgs",
        "Launch arguments",
        "Additional CLI arguments passed to codex app-server on session start.",
        "",
    ),
];

fn line_color() -> Color32 {
    tint(rgb(0x1c1e2a), 0.5)
}

/// The models of an account that the person took out of the list.
fn hidden_models(settings: &Value, account: &str) -> Vec<String> {
    let hidden = settings["providerModelPreferences"][account]["hiddenModels"].as_array();
    hidden.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl App {
    pub fn is_hidden_model(&self, account: &str, model: &str) -> bool {
        hidden_models(&self.config.settings, account).iter().any(|hidden| hidden == model)
    }

    pub fn is_favorite_model(&self, account: &str, model: &str) -> bool {
        let known = self.config.settings["favorites"].as_array();
        known.into_iter().flatten().any(|one| one["provider"] == account && one["model"] == model)
    }

    pub fn set_favorite_model(&mut self, account: &str, model: &str, favorite: bool) {
        let one = json!({ "provider": account, "model": model, "favorite": favorite });
        self.change_settings(json!({ "setModelFavorites": [one] }));
    }

    fn change_settings(&mut self, patch: Value) {
        self.ask("server.updateSettings", json!({ "patch": patch }), Topic::Action("The setting was not saved"));
    }

    pub fn settings_page(&mut self, ui: &mut Ui, area: Rect) {
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt("settings").auto_shrink(false).show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let area = Rect::from_min_size(corner, area.size());
            let bottom = self.accounts(ui, area);
            ui.allocate_rect(Rect::from_min_max(corner, pos2(area.right() - 16.0, bottom + 24.0)), Sense::hover());
        });
    }

    /// The accounts and the one that is chosen. Gives where they end.
    fn accounts(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let width = (area.width() - 40.0).min(848.0);
        let left = area.center().x - width / 2.0;
        let painter = ui.painter().clone();
        sm(TEXT).size(16.0, 24.0).weight(600.0).at(&painter, pos2(left + 15.0, area.top() + 22.0), "Providers");
        let checked = self.config.providers.iter().filter_map(|it| clock::parse(it["checkedAt"].as_str()?)).max();
        let words = match checked.map(|at| clock::ago(at, self.now)).as_deref() {
            None => "Check again".to_owned(),
            Some("now") => "Checked just now".to_owned(),
            Some(ago) => format!("Checked {ago} ago"),
        };
        let words = xs(TEXT).weight(500.0).lay(&painter, &words, 160.0);
        let again = Rect::from_min_size(
            pos2(left + width - 34.0 - words.size().x, area.top() + 24.0),
            vec2(words.size().x + 20.0, 24.0),
        );
        let response = ui.interact(again, ui.scope_id().with("again"), Sense::click());
        let color = if response.hovered() { TEXT } else { MUTED };
        icons::REFRESH_CW.at(&painter, again.min + vec2(0.0, 5.0), 14.0, color);
        painter.galley_with_override_text_color(again.min + vec2(20.0, 4.0), words, color);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Check again").clicked() {
            self.ask("server.refreshProviders", json!({}), Topic::Action("The accounts were not checked"));
        }
        let shown = |provider: &&Value| provider["enabled"] == true || provider["installed"] == true;
        let providers: Vec<Value> = self.config.providers.iter().filter(shown).cloned().collect();
        let chosen = self.pages.account.clone().filter(|id| providers.iter().any(|it| it["instanceId"] == id.as_str()));
        let chosen = chosen.or_else(|| providers.first().and_then(|it| it["instanceId"].as_str()).map(str::to_owned));

        let top = area.top() + 62.0;
        let card = Rect::from_min_size(pos2(left, top), vec2(width, 0.0));
        // The frame lies below the rest, and its height is known at the end.
        let frame = [painter.add(egui::Shape::Noop), painter.add(egui::Shape::Noop), painter.add(egui::Shape::Noop)];
        let mut y = top + 1.0;
        for provider in &providers {
            let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
            let row = Rect::from_min_size(pos2(card.left() + 1.0, y), vec2(271.0, 83.0));
            let response = ui.interact(row, ui.scope_id().with(("account", &id)), Sense::click());
            if chosen.as_ref() == Some(&id) {
                let round = egui::CornerRadius { nw: if y < top + 2.0 { 11 } else { 0 }, ..Default::default() };
                painter.rect_filled(row, round, tint(TEXT, 0.06));
            }
            let (icon, color) = brand(provider["driver"].as_str().unwrap_or_default()).unwrap_or((icons::BOT, MUTED));
            icon.brand_or_icon(&painter, row.min + vec2(26.0, 22.0), 16.0, color);
            let name = self.config.account_name(&id);
            let end = sm(TEXT).weight(500.0).within(&painter, row.min + vec2(48.0, 12.0), &name, 110.0);
            xs(MUTED).mono().within(&painter, row.min + vec2(56.0 + end, 14.0), &version_of(provider), 80.0);
            let state = xs(tint(MUTED, 0.8)).size(12.0, 18.0).wrap(&painter, &state_of(provider), 165.0);
            painter.galley(row.min + vec2(48.0, 34.0), state, MUTED);
            theme::rule(&painter, row.left(), row.right(), row.bottom() - 1.0, line_color());
            let on = provider["enabled"] == true;
            if switch(ui, pos2(row.left() + 225.0, y + 32.0), &id, on).clicked() {
                self.change_account(&id, |instance| instance["enabled"] = (!on).into());
            } else if response.clicked() {
                self.pages.account = Some(id);
                self.pages.variable = None;
            }
            y += 83.0;
        }
        if let Some(provider) = providers.iter().find(|it| it["instanceId"].as_str() == chosen.as_deref()) {
            let place = Rect::from_min_size(pos2(card.left() + 273.0, top), vec2(width - 273.0, 0.0));
            y = y.max(self.account_page(ui, place, provider));
        }
        let card = card.with_max_y(y.max(area.bottom() - 6.0));
        let line = tint(rgb(0x1c1c2a), 0.6);
        painter.set(frame[0], egui::epaint::RectShape::filled(card, 12.0, tint(theme::SURFACE, 0.4)));
        let stroke = egui::Stroke::new(1.0, line);
        painter.set(frame[1], egui::epaint::RectShape::stroke(card, 12.0, stroke, egui::StrokeKind::Inside));
        painter.set(frame[2], egui::Shape::vline(card.left() + 272.0, card.y_range(), stroke));
        card.bottom()
    }

    /// Everything about one account below its name. Gives where it ends.
    fn account_page(&mut self, ui: &mut Ui, area: Rect, provider: &Value) -> f32 {
        let painter = ui.painter().clone();
        let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
        let driver = provider["driver"].as_str().unwrap_or_default().to_owned();
        let left = area.left() + 17.0;
        let right = area.right() - 16.0;
        let (icon, color) = brand(&driver).unwrap_or((icons::BOT, MUTED));
        icon.brand_or_icon(&painter, pos2(left + 8.0, area.top() + 31.0), 16.0, color);
        let name = self.config.account_name(&id);
        let head = |words: &str, at: egui::Pos2| sm(TEXT).size(16.0, 24.0).weight(600.0).at(&painter, at, words);
        head(&name, pos2(left + 27.0, area.top() + 19.0));
        let version = xs(MUTED).mono().lay(&painter, &version_of(provider), 120.0);
        painter.galley(pos2(right - version.size().x, area.top() + 22.0), version, MUTED);
        sm(TEXT).weight(500.0).at(&painter, pos2(left, area.top() + 68.0), "Status");
        let state = xs(MUTED).wrap(&painter, &state_of(provider), area.width() - 40.0);
        painter.galley(pos2(left, area.top() + 94.0), state, MUTED);
        let mut y = area.top() + 124.0;
        if let Some(message) = provider["message"].as_str() {
            let words = xs(theme::WARNING).wrap(&painter, message, area.width() - 40.0);
            y += words.size().y + 8.0;
            painter.galley(pos2(left, area.top() + 120.0), words, theme::WARNING);
        }
        let instance = self.instance(&id, &driver);
        theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, line_color());
        let display = Field { name: "displayName", title: "Display name", about: "", usual: "" };
        y = self.setting(ui, area, y, &id, &instance, &display, &name);
        let fields = match driver.as_str() {
            "claudeAgent" => CLAUDE,
            "codex" => CODEX,
            _ => &[],
        };
        if !fields.is_empty() {
            head("Runtime", pos2(left, y + 24.0));
            y += 58.0;
        }
        for (place, field) in fields.iter().enumerate() {
            if place > 0 {
                theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, line_color());
            }
            y = self.setting(ui, area, y, &id, &instance, field, field.usual);
        }
        head("Environment", pos2(left, y + 24.0));
        y = self.variables(ui, area, y + 58.0, &id, &instance);
        head("Models", pos2(left, y + 24.0));
        y = self.models(ui, area, y + 62.0, &id, provider);
        let words = "Sign in and out in a terminal. More settings are in the web app.";
        xs(MUTED).at(&painter, pos2(left, y + 14.0), words);
        y + 48.0
    }

    /// One setting with its field. It is saved when the field is left. Gives where it ends.
    #[allow(clippy::too_many_arguments)]
    fn setting(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        y: f32,
        id: &str,
        instance: &Value,
        field: &Field,
        usual: &str,
    ) -> f32 {
        let painter = ui.painter().clone();
        let left = area.left() + 17.0;
        let about = xs(MUTED).size(12.0, 18.0).wrap(&painter, field.about, area.width() - 290.0);
        let height = if field.about.is_empty() { 53.0 } else { 48.0 + about.size().y };
        let title = if field.about.is_empty() { y + 16.0 } else { y + 12.0 };
        sm(TEXT).weight(500.0).at(&painter, pos2(left, title), field.title);
        painter.galley(pos2(left, y + 36.0), about, MUTED);
        let now = if field.name == "displayName" { &instance["displayName"] } else { &instance["config"][field.name] };
        let now = now.as_str().unwrap_or_default().to_owned();
        let place = Rect::from_min_size(pos2(area.right() - 240.0, y + height / 2.0 - 14.0), vec2(224.0, 28.0));
        if let Some(typed) = self.typed(ui, place, &format!("{id}/{}", field.name), &now, usual, false) {
            self.change_account(id, |instance| {
                let target = if field.name == "displayName" { instance } else { &mut instance["config"] };
                if typed.is_empty() {
                    target.as_object_mut().map(|target| target.remove(field.name));
                } else {
                    target[field.name] = typed.into();
                }
            });
        }
        y + height
    }

    /// A field whose text counts when it is left. Gives the text if it is another one then.
    fn typed(&mut self, ui: &mut Ui, place: Rect, key: &str, now: &str, usual: &str, mono: bool) -> Option<String> {
        self.typed_as(ui, place, key, now, usual, mono, false)
    }

    /// The same, with dots instead of letters for a secret.
    #[allow(clippy::too_many_arguments)]
    fn typed_as(
        &mut self,
        ui: &mut Ui,
        place: Rect,
        key: &str,
        now: &str,
        usual: &str,
        mono: bool,
        secret: bool,
    ) -> Option<String> {
        let painter = ui.painter().clone();
        theme::fill(&painter, place, 8.0, tint(rgb(0x2c2c3b), 0.32));
        let look = if mono { sm(TEXT).size(13.0, 20.0).mono() } else { sm(TEXT) };
        let text = self.pages.typing.entry(key.to_owned()).or_insert_with(|| now.to_owned());
        let edit = egui::TextEdit::singleline(text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let inner = place.shrink2(vec2(10.0, 4.0));
        let edit = edit.password(secret).id(ui.scope_id().with(key)).font(look.format().font_id);
        let edit = ui.put(inner, edit);
        if text.is_empty() {
            theme::Type { color: MUTED, ..look }.within(&painter, inner.min, usual, inner.width());
        }
        theme::outline(&painter, place, 8.0, if edit.has_focus() { theme::FOCUS } else { theme::INPUT });
        if !edit.lost_focus() {
            return None;
        }
        let typed = text.trim().to_owned();
        self.pages.typing.remove(key);
        (typed != now).then_some(typed)
    }

    /// The variables an agent is started with. Values that were kept secret never come back.
    fn variables(&mut self, ui: &mut Ui, area: Rect, top: f32, id: &str, instance: &Value) -> f32 {
        let painter = ui.painter().clone();
        let (left, right) = (area.left() + 17.0, area.right() - 16.0);
        sm(TEXT).weight(500.0).at(&painter, pos2(left, top), "Variables");
        let about = "API keys, base URLs, and other per-instance CLI settings.";
        xs(MUTED).within(&painter, pos2(left, top + 24.0), about, area.width() - 170.0);
        let add = Rect::from_min_size(pos2(right - 118.0, top + 6.0), vec2(118.0, 28.0));
        if button(ui, add, "Add variable", "Add variable", false).clicked() {
            self.pages.variable = Some(Default::default());
        }
        let mut y = top + 54.0;
        let known = instance["environment"].as_array().cloned().unwrap_or_default();
        let wide = right - left - 36.0;
        let mut change: Option<Vec<Value>> = None;
        for (place, one) in known.iter().enumerate() {
            let name = one["name"].as_str().unwrap_or_default().to_owned();
            let secret = one["sensitive"] == true;
            sm(TEXT).size(13.0, 20.0).mono().within(&painter, pos2(left, y + 4.0), &name, wide * 0.4);
            let field = Rect::from_min_size(pos2(left + wide * 0.42, y), vec2(wide * 0.58, 28.0));
            let now = if secret { "" } else { one["value"].as_str().unwrap_or_default() };
            let usual = if secret { "Stored, and never shown" } else { "value" };
            let key = format!("{id}/variable/{name}");
            if let Some(value) = self.typed_as(ui, field, &key, now, usual, true, secret) {
                let mut all = known.clone();
                all[place] = json!({ "name": name, "value": value, "sensitive": secret, "valueRedacted": false });
                change = Some(all);
            }
            let cross = square(right - 26.0, y + 2.0, 24.0);
            if icon_button(ui, cross, &format!("Remove {name}"), icons::X, 14.0, MUTED).clicked() {
                let mut all = known.clone();
                all.remove(place);
                change = Some(all);
            }
            y += 36.0;
        }
        if let Some((mut name, mut value)) = self.pages.variable.take() {
            let mut open = true;
            for (text, usual, wide_from, wide_to) in [(&mut name, "NAME", 0.0, 0.4), (&mut value, "value", 0.42, 1.0)] {
                let place = Rect::from_min_max(pos2(left + wide * wide_from, y), pos2(left + wide * wide_to, y + 28.0));
                theme::fill(&painter, place, 8.0, tint(rgb(0x2c2c3b), 0.32));
                let look = sm(TEXT).size(13.0, 20.0).mono();
                // A new variable is always kept secret, so its value is not shown either.
                let edit = egui::TextEdit::singleline(text).password(usual == "value");
                let edit = edit.frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
                let inner = place.shrink2(vec2(10.0, 4.0));
                let edit =
                    ui.put(inner, edit.id(ui.scope_id().with(("new variable", usual))).font(look.format().font_id));
                if text.is_empty() {
                    theme::Type { color: MUTED, ..look }.at(&painter, inner.min, usual);
                }
                theme::outline(&painter, place, 8.0, if edit.has_focus() { theme::FOCUS } else { theme::INPUT });
            }
            let cross = square(right - 26.0, y + 2.0, 24.0);
            open &= !icon_button(ui, cross, "Forget the new variable", icons::X, 14.0, MUTED).clicked();
            y += 36.0;
            let fits = is_variable(&name) && !known.iter().any(|one| one["name"] == name.as_str());
            xs(MUTED).at(&painter, pos2(left, y + 4.0), "The value is stored separately and never shown again.");
            let save = Rect::from_min_size(pos2(right - 60.0, y), vec2(60.0, 24.0));
            if button(ui, save, "Save", "Save the variable", fits).clicked() && fits {
                let mut all = known.clone();
                all.push(json!({ "name": name, "value": value, "sensitive": true, "valueRedacted": false }));
                change = Some(all);
                open = false;
            }
            y += 32.0;
            self.pages.variable = open.then_some((name, value));
        }
        if let Some(all) = change {
            self.change_account(id, |instance| instance["environment"] = all.into());
        }
        y
    }

    /// Which models of an account are offered, and which of them stand first.
    fn models(&mut self, ui: &mut Ui, area: Rect, top: f32, id: &str, provider: &Value) -> f32 {
        let painter = ui.painter().clone();
        let (left, right) = (area.left() + 17.0, area.right() - 16.0);
        let models = provider["models"].as_array().cloned().unwrap_or_default();
        let hidden = hidden_models(&self.config.settings, id);
        let all_hidden = !models.is_empty() && hidden.len() >= models.len();
        let count = format!("{} model{}", models.len(), if models.len() == 1 { "" } else { "s" });
        let mut changes = Vec::new();
        let words = if all_hidden { "Enable all" } else { "Disable all" };
        let words = xs(TEXT).weight(500.0).lay(&painter, words, 100.0);
        let all = Rect::from_min_size(pos2(left, top), words.size() + vec2(16.0, 8.0));
        let response = ui.interact(all, ui.scope_id().with("all models"), Sense::click());
        if response.hovered() {
            theme::fill(&painter, all, 6.0, theme::HOVER);
        }
        painter.galley(all.min + vec2(8.0, 4.0), words, TEXT);
        xs(MUTED).at(&painter, pos2(all.right() + 8.0, top + 4.0), &count);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let slugs = models.iter().filter_map(|model| model["slug"].as_str());
            changes.extend(slugs.map(|slug| json!({ "provider": id, "model": slug, "hidden": !all_hidden })));
        }
        let mut y = top + 34.0;
        for model in &models {
            let slug = model["slug"].as_str().unwrap_or_default();
            let star = square(left + 4.0, y, 24.0);
            let favorite = self.is_favorite_model(id, slug);
            let color = if favorite { theme::WARNING_TEXT } else { tint(MUTED, 0.6) };
            if icon_button(ui, star, &format!("Favorite {slug}"), icons::STAR, 14.0, color).clicked() {
                self.set_favorite_model(id, slug, !favorite);
            }
            let name = model["name"].as_str().unwrap_or(slug);
            let end = xs(TEXT).weight(500.0).within(&painter, pos2(left + 34.0, y + 4.0), name, 200.0);
            xs(tint(MUTED, 0.7)).mono().within(
                &painter,
                pos2(left + 42.0 + end, y + 4.0),
                slug,
                right - left - end - 100.0,
            );
            let on = !hidden.iter().any(|one| one == slug);
            if switch(ui, pos2(right - 30.0, y + 3.0), &format!("model {slug}"), on).clicked() {
                changes.push(json!({ "provider": id, "model": slug, "hidden": on }));
            }
            y += 28.0;
        }
        if !changes.is_empty() {
            self.change_settings(json!({ "setModelsHidden": changes }));
        }
        y
    }

    /// An account as the settings keep it. One that was never changed has only its kind.
    fn instance(&self, id: &str, driver: &str) -> Value {
        let own = &self.config.settings["providerInstances"][id];
        let mut instance = if own.is_object() { own.clone() } else { json!({ "driver": driver }) };
        if !instance["config"].is_object() {
            let old = &self.config.settings["providers"][id];
            instance["config"] = if old.is_object() { old.clone() } else { json!({}) };
        }
        instance
    }

    pub fn change_account(&mut self, id: &str, change: impl FnOnce(&mut Value)) {
        let driver = self.config.provider(id).and_then(|it| it["driver"].as_str()).unwrap_or(id).to_owned();
        let mut instance = self.instance(id, &driver);
        change(&mut instance);
        let mutation = json!({ "operation": "upsert", "instanceId": id, "instance": instance });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        self.ask("server.updateSettings", payload, Topic::Action("The setting was not saved"));
    }
}

/// A name that a system takes for a variable.
fn is_variable(name: &str) -> bool {
    let first = name.chars().next();
    first.is_some_and(|it| it.is_ascii_alphabetic() || it == '_')
        && name.chars().all(|it| it.is_ascii_alphanumeric() || it == '_')
}

fn version_of(provider: &Value) -> String {
    provider["version"].as_str().map(|version| format!("v{version}")).unwrap_or_default()
}

fn state_of(provider: &Value) -> String {
    let label = provider["auth"]["label"].as_str().map(|label| format!(" · {label}")).unwrap_or_default();
    match (provider["installed"].as_bool(), provider["auth"]["status"].as_str()) {
        (Some(false), _) => "Not installed".into(),
        (_, Some("authenticated")) => format!("Authenticated{label}"),
        (_, Some("unauthenticated")) => "Not signed in".into(),
        _ if provider["status"] == "ready" => "Available".into(),
        _ => provider["status"].as_str().unwrap_or("Unknown").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_models_and_names_of_variables() {
        let settings = json!({ "providerModelPreferences": { "codex": { "hiddenModels": ["a", "b"] } } });
        assert_eq!(hidden_models(&settings, "codex"), ["a", "b"]);
        assert!(hidden_models(&settings, "claudeAgent").is_empty());
        assert!(is_variable("API_KEY2") && !is_variable("2A") && !is_variable("A-B") && !is_variable(""));
    }
}
