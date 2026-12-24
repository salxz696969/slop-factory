//! The pages over the window: settings, the activity log with the ideas, and what is not there yet.

use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::composer::{brand, take_shortcut};
use crate::log::Answer;
use crate::palette::{SCRIM, idea_field, sheet_frame};
use crate::spend::{Spend, TABS};
use crate::theme::{self, MUTED, PRIMARY, TEXT, icons, rgb, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sheet {
    Settings,
    Usage,
    Activity,
}

impl Sheet {
    pub fn name(self) -> &'static str {
        match self {
            Sheet::Settings => "Settings",
            Sheet::Usage => "Usage",
            Sheet::Activity => "Activity",
        }
    }
}

/// What the open page holds.
#[derive(Default)]
pub struct Pages {
    ideas_shown: bool,
    pub week: bool,
    pub all_times: bool,
    pub events: Option<Result<Vec<Value>, String>>,
    ideas: Option<Result<Vec<Value>, String>>,
    new_idea: String,
    account: Option<String>,
    pub spend: Spend,
    /// Text of a setting while it is typed, by its account and name.
    typing: BTreeMap<String, String>,
}

fn list_of(answer: Result<Value, String>, name: &str) -> Result<Vec<Value>, String> {
    answer.map(|mut answer| match answer[name].take() {
        Value::Array(list) => list,
        _ => Vec::new(),
    })
}

/// Words of which one is on. Gives the place of another one that was chosen.
pub fn segments(ui: &Ui, right: f32, top: f32, names: &[&str], on: usize) -> Option<usize> {
    let painter = ui.painter();
    let words: Vec<_> = names.iter().map(|name| sm(TEXT).weight(500.0).lay(painter, name, 200.0)).collect();
    let width: f32 = words.iter().map(|words| words.size().x + 24.0).sum::<f32>() + 2.0;
    let whole = Rect::from_min_size(pos2(right - width, top), vec2(width, 28.0));
    theme::fill(painter, whole, 8.0, tint(rgb(0x2a2a3c), 0.4));
    let mut left = whole.left() + 2.0;
    let mut chosen = None;
    for (place, words) in words.into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(left, top + 2.0), vec2(words.size().x + 22.0, 24.0));
        if place == on {
            theme::fill(painter, rect, 6.0, tint(rgb(0x2b2b3c), 0.72));
        }
        let response = ui.interact(rect, ui.scope_id().with((names[place], place)), Sense::click());
        let color = if place == on || response.hovered() { TEXT } else { MUTED };
        painter.galley_with_override_text_color(rect.min + vec2(11.0, 2.0), words, color);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && place != on {
            chosen = Some(place);
        }
        left = rect.right() + 2.0;
    }
    chosen
}

/// Two words of which one is on, as the web app has them for a choice of two.
pub fn pair(ui: &Ui, right: f32, top: f32, names: [&str; 2], second: &mut bool) -> bool {
    let chosen = segments(ui, right, top, &names, usize::from(*second));
    *second ^= chosen.is_some();
    chosen.is_some()
}

pub fn switch(ui: &Ui, at: egui::Pos2, name: &str, on: bool) -> Response {
    let rect = Rect::from_min_size(at, vec2(30.0, 18.0));
    let response = ui.interact(rect.expand(4.0), ui.scope_id().with(("switch", name)), Sense::click());
    theme::fill(ui.painter(), rect, 9.0, if on { PRIMARY } else { theme::INPUT });
    let x = if on { rect.right() - 9.0 } else { rect.left() + 9.0 };
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.0, if on { theme::CANVAS } else { MUTED });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    pub fn open_sheet(&mut self, sheet: Sheet) {
        self.sheet = Some(sheet);
        match sheet {
            Sheet::Activity => self.load_activity(),
            Sheet::Usage => {
                self.read_limits(false);
                if self.stored.usage_tab > 0 {
                    self.read_spend(true, false);
                }
            }
            Sheet::Settings => {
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
        self.post_activity(json!({ "op": "ideas" }), |outcome| Some(Answer::Ideas(outcome)));
    }

    pub fn hear_activity(&mut self) {
        while let Ok(answer) = self.log.receive.try_recv() {
            match answer {
                Answer::Events(outcome) => self.pages.events = Some(list_of(outcome, "events")),
                Answer::Ideas(outcome) => self.pages.ideas = Some(list_of(outcome, "ideas")),
                Answer::Saved(outcome) => {
                    self.idea_saved(outcome.is_ok());
                    if outcome.is_ok() {
                        self.pages.ideas = Some(list_of(outcome, "ideas"));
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
        let Some(sheet) = self.sheet else { return };
        let busy = self.idea.open || self.palette.open || self.question.is_some();
        let mut close = !busy && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let window = ui.ctx().content_rect();
        let size = (window.size() - vec2(160.0, 80.0)).min(vec2(1280.0, 1000.0)).max(vec2(420.0, 280.0));
        let modal = egui::Modal::new(egui::Id::unique("sheet")).frame(sheet_frame(16).fill(theme::CANVAS));
        let shown = modal.backdrop_color(SCRIM).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let painter = ui.painter().clone();
            let title = if sheet == Sheet::Activity && self.pages.ideas_shown { "Ideas" } else { sheet.name() };
            sm(TEXT).weight(500.0).at(&painter, rect.min + vec2(20.0, 13.5), title);
            theme::rule(&painter, rect.left(), rect.right(), rect.top() + 48.0, theme::BORDER);
            let cross = Rect::from_min_size(pos2(rect.right() - 36.0, rect.top() + 9.5), vec2(28.0, 28.0));
            if icon_button(ui, cross, "Close", icons::X, 16.0, MUTED).clicked() {
                close = true;
            }
            let body = rect.with_min_y(rect.top() + 49.0);
            match sheet {
                Sheet::Settings => self.settings_page(ui, body),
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
                    if let Some(tab) = segments(ui, cross.left() - 8.0, rect.top() + 9.5, &TABS, on) {
                        self.stored.usage_tab = tab as u8;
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
            self.composer.focus = true;
        }
    }

    pub fn delete_log(&mut self) {
        self.post_activity(json!({ "op": "clear" }), |outcome| Some(Answer::Cleared(outcome)));
    }

    fn ideas_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 60.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let painter = ui.painter().clone();
        let field = Rect::from_min_size(pos2(left, area.top() + 24.0), vec2(width, 60.0));
        let enter = ui.input_mut(|input| !input.modifiers.shift && input.consume_key(Modifiers::NONE, Key::Enter));
        idea_field(ui, field, &mut self.pages.new_idea, false);
        let hint = "Press Enter to add it. Alt+N opens a box for this from anywhere in the app.";
        xs(MUTED).at(&painter, field.left_bottom() + vec2(0.0, 6.0), hint);
        if enter && !self.pages.new_idea.trim().is_empty() {
            let text = std::mem::take(&mut self.pages.new_idea);
            self.post_activity(json!({ "op": "idea.add", "text": text.trim(), "where": "activity" }), |outcome| {
                Some(Answer::Saved(outcome))
            });
        }
        let mut change = None;
        let list = area.with_min_y(field.bottom() + 36.0);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().id_salt("ideas").auto_shrink(false).show(&mut inside, |ui| {
            let ideas = match &self.pages.ideas {
                None => return,
                Some(Err(_)) => {
                    let words = "Your ideas could not be read. Close this page and open it again.";
                    sm(MUTED).at(ui.painter(), pos2(left, ui.max_rect().top()), words);
                    return;
                }
                Some(Ok(ideas)) if ideas.is_empty() => {
                    sm(MUTED).at(ui.painter(), pos2(left, ui.max_rect().top()), "No ideas yet.");
                    return;
                }
                Some(Ok(ideas)) => ideas,
            };
            let (done, open): (Vec<_>, Vec<_>) = ideas.iter().partition(|idea| idea["done"] == true);
            let mut y = ui.max_rect().top();
            let start = y;
            for (place, idea) in open.iter().chain(done.iter()).enumerate() {
                if place == open.len() {
                    xs(MUTED).weight(500.0).at(ui.painter(), pos2(left, y + 12.0), "Done");
                    y += 36.0;
                }
                let finished = idea["done"] == true;
                let color = if finished { MUTED } else { TEXT };
                let words = sm(color).wrap(ui.painter(), idea["text"].as_str().unwrap_or_default(), width - 70.0);
                let height = words.size().y.max(20.0) + 28.0;
                let tick = Rect::from_min_size(pos2(left, y + 1.0), vec2(18.0, 18.0));
                let response = ui.interact(tick.expand(3.0), ui.scope_id().with(("tick", place)), Sense::click());
                theme::outline(ui.painter(), tick, 4.0, if finished { PRIMARY } else { tint(TEXT, 0.5) });
                if finished {
                    theme::fill(ui.painter(), tick, 4.0, PRIMARY);
                    icons::CHECK.draw(ui.painter(), tick.center(), 12.0, TEXT);
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    change = Some(json!({ "op": "idea.done", "source": idea["source"], "done": !finished }));
                }
                ui.painter().galley(pos2(left + 30.0, y), words, color);
                let written = idea["written"].as_str().unwrap_or_default();
                xs(MUTED).at(ui.painter(), pos2(left + 30.0, y + height - 26.0), written);
                let bin = Rect::from_min_size(pos2(left + width - 24.0, y - 2.0), vec2(24.0, 24.0));
                if icon_button(ui, bin, &format!("Delete idea {place}"), icons::TRASH_2, 14.0, MUTED).clicked() {
                    change = Some(json!({ "op": "idea.delete", "source": idea["source"] }));
                }
                y += height;
            }
            ui.allocate_rect(Rect::from_min_max(pos2(left, start), pos2(left + width, y + 20.0)), Sense::hover());
        });
        if let Some(change) = change {
            self.post_activity(change, |outcome| Some(Answer::Ideas(outcome)));
        }
    }

    /// The accounts of the agents, and how each is started.
    fn settings_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 40.0).min(848.0);
        let left = area.center().x - width / 2.0;
        let painter = ui.painter().clone();
        sm(TEXT).size(16.0, 24.0).weight(600.0).at(&painter, pos2(left + 15.0, area.top() + 22.0), "Providers");
        let again = Rect::from_min_size(pos2(left + width - 100.0, area.top() + 24.0), vec2(90.0, 24.0));
        let response = ui.interact(again, ui.scope_id().with("again"), Sense::click());
        let color = if response.hovered() { TEXT } else { MUTED };
        icons::REFRESH_CW.at(&painter, again.min + vec2(0.0, 5.0), 14.0, color);
        xs(color).weight(500.0).at(&painter, again.min + vec2(20.0, 4.0), "Check again");
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.ask("server.refreshProviders", json!({}), Topic::Action("The accounts were not checked"));
        }
        let card = Rect::from_min_max(pos2(left, area.top() + 62.0), pos2(left + width, area.bottom() - 6.0));
        theme::fill(&painter, card, 12.0, tint(theme::SURFACE, 0.4));
        theme::outline(&painter, card, 12.0, tint(rgb(0x1c1c2a), 0.6));
        painter.vline(card.left() + 272.0, card.y_range(), egui::Stroke::new(1.0, tint(rgb(0x1c1c2a), 0.6)));
        let shown = |provider: &&Value| provider["enabled"] == true || provider["installed"] == true;
        let providers: Vec<Value> = self.config.providers.iter().filter(shown).cloned().collect();
        let chosen = self.pages.account.clone().filter(|id| providers.iter().any(|it| it["instanceId"] == id.as_str()));
        let chosen = chosen.or_else(|| providers.first().and_then(|it| it["instanceId"].as_str()).map(str::to_owned));
        let mut y = card.top() + 1.0;
        for provider in &providers {
            let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
            let row = Rect::from_min_size(pos2(card.left() + 1.0, y), vec2(271.0, 83.0));
            let response = ui.interact(row, ui.scope_id().with(("account", &id)), Sense::click());
            if chosen.as_ref() == Some(&id) {
                painter.rect_filled(
                    row,
                    egui::CornerRadius { nw: if y < card.top() + 2.0 { 11 } else { 0 }, ..Default::default() },
                    tint(TEXT, 0.06),
                );
            }
            let (icon, color) = brand(provider["driver"].as_str().unwrap_or_default()).unwrap_or((icons::BOT, MUTED));
            icon.brand_or_icon(&painter, row.min + vec2(26.0, 22.0), 16.0, color);
            let name = self.config.account_name(&id);
            let end = sm(TEXT).weight(500.0).within(&painter, row.min + vec2(48.0, 12.0), &name, 110.0);
            let version = provider["version"].as_str().map(|version| format!("v{version}")).unwrap_or_default();
            xs(MUTED).mono().within(&painter, row.min + vec2(56.0 + end, 14.0), &version, 80.0);
            let state = xs(tint(MUTED, 0.8)).size(12.0, 18.0).wrap(&painter, &state_of(provider), 165.0);
            painter.galley(row.min + vec2(48.0, 34.0), state, MUTED);
            theme::rule(&painter, row.left(), row.right(), row.bottom() - 1.0, tint(rgb(0x1c1e2a), 0.5));
            let on = provider["enabled"] == true;
            if switch(ui, pos2(row.left() + 225.0, y + 32.0), &id, on).clicked() {
                self.change_account(&id, |instance| instance["enabled"] = (!on).into());
            } else if response.clicked() {
                self.pages.account = Some(id);
            }
            y += 83.0;
        }
        if let Some(provider) = providers.iter().find(|it| it["instanceId"].as_str() == chosen.as_deref()) {
            self.account_page(ui, Rect::from_min_max(pos2(card.left() + 273.0, card.top()), card.max), provider);
        }
    }

    fn account_page(&mut self, ui: &mut Ui, area: Rect, provider: &Value) {
        let painter = ui.painter().clone();
        let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
        let driver = provider["driver"].as_str().unwrap_or_default().to_owned();
        let left = area.left() + 17.0;
        let (icon, color) = brand(&driver).unwrap_or((icons::BOT, MUTED));
        icon.brand_or_icon(&painter, pos2(left + 8.0, area.top() + 31.0), 16.0, color);
        let name = self.config.account_name(&id);
        sm(TEXT).size(16.0, 24.0).weight(600.0).at(&painter, pos2(left + 27.0, area.top() + 19.0), &name);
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
        let fields: &[(&str, &str, &str)] = match driver.as_str() {
            "claudeAgent" => &[
                ("displayName", "Display name", "The name in the thread list and the menus."),
                ("binaryPath", "Binary path", "Path to the Claude binary used by this account."),
                ("homePath", "Home path", "Folder with the sign-in and settings of this account."),
                ("launchArgs", "Launch arguments", "Added when Claude Code starts."),
            ],
            "codex" => &[
                ("displayName", "Display name", "The name in the thread list and the menus."),
                ("binaryPath", "Binary path", "Path to the Codex binary used by this account."),
                ("homePath", "CODEX_HOME path", "Custom Codex home and config directory."),
                ("launchArgs", "Launch arguments", "Added when Codex starts."),
            ],
            _ => &[("displayName", "Display name", "The name in the thread list and the menus.")],
        };
        for (field, title, about) in fields {
            theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, tint(rgb(0x1c1e2a), 0.5));
            sm(TEXT).weight(500.0).at(&painter, pos2(left, y + 13.0), title);
            xs(MUTED).within(&painter, pos2(left, y + 37.0), about, area.width() - 290.0);
            let now = if *field == "displayName" { &instance["displayName"] } else { &instance["config"][*field] };
            let now = now.as_str().unwrap_or_default().to_owned();
            let key = format!("{id}/{field}");
            let place = Rect::from_min_size(pos2(area.right() - 240.0, y + 19.0), vec2(224.0, 28.0));
            theme::fill(&painter, place, 8.0, tint(rgb(0x2c2c3b), 0.32));
            let text = self.pages.typing.entry(key.clone()).or_insert_with(|| now.clone());
            let edit = egui::TextEdit::singleline(text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
            let edit = ui.put(place.shrink2(vec2(10.0, 4.0)), edit.font(sm(TEXT).format().font_id));
            theme::outline(&painter, place, 8.0, if edit.has_focus() { theme::FOCUS } else { theme::INPUT });
            if edit.lost_focus() {
                let typed = text.trim().to_owned();
                if typed != now {
                    self.change_account(&id, |instance| {
                        let target = if *field == "displayName" { instance } else { &mut instance["config"] };
                        if typed.is_empty() {
                            target.as_object_mut().map(|target| target.remove(*field));
                        } else {
                            target[*field] = typed.clone().into();
                        }
                    });
                }
                self.pages.typing.remove(&key);
            }
            y += 67.0;
        }
        theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, tint(rgb(0x1c1e2a), 0.5));
        let words = "Sign in and out in a terminal. More settings are in the web app.";
        xs(MUTED).at(&painter, pos2(left, y + 14.0), words);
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

    fn change_account(&mut self, id: &str, change: impl FnOnce(&mut Value)) {
        let driver = self.config.provider(id).and_then(|it| it["driver"].as_str()).unwrap_or(id).to_owned();
        self.change_account_of(id, &driver, change);
    }

    pub fn change_account_of(&mut self, id: &str, driver: &str, change: impl FnOnce(&mut Value)) {
        let mut instance = self.instance(id, driver);
        change(&mut instance);
        let mutation = json!({ "operation": "upsert", "instanceId": id, "instance": instance });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        self.ask("server.updateSettings", payload, Topic::Action("The setting was not saved"));
    }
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
