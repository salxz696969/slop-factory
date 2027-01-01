//! The settings: the accounts of the agents, how each is started, and which models are offered.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::composer::{brand, button};
use crate::machine::{color_field, color_of, name_of};
use crate::pages::switch;
use crate::reader::Hint;
use crate::theme::{self, icons, rgb, sm, tint, xs};
use crate::warnings::{advice_sign, state_color};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use slop_factory_server::agents;

/// A setting with its words and what counts while it is empty.
pub struct Field {
    pub name: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub usual: &'static str,
}

const fn field(name: &'static str, title: &'static str, about: &'static str, usual: &'static str) -> Field {
    Field { name, title, about, usual }
}

const CLAUDE: &[Field] = &[
    field("binaryPath", "Binary path", "Path to the Claude binary used by this instance.", "claude"),
    field(
        "homePath",
        "CLAUDE_CONFIG_DIR path",
        "Custom Claude home and config directory. Keeps .claude.json and .claude separate.",
        "~/.claude",
    ),
    field("launchArgs", "Launch arguments", "Additional CLI arguments passed on session start.", "e.g. --chrome"),
];
const GOOGLE: &[Field] =
    &[field("binaryPath", "Binary path", "Google Antigravity CLI. Run agy login to sign in.", "agy")];
const CODEX: &[Field] = &[
    field("binaryPath", "Binary path", "Path to the Codex binary used by this instance.", "codex"),
    field("homePath", "CODEX_HOME path", "Custom Codex home and config directory.", "~/.codex"),
    field(
        "shadowHomePath",
        "Shadow home path",
        "Account-specific Codex home. Keeps auth.json separate while sharing state from CODEX_HOME.",
        "~/.codex-slop/personal",
    ),
    field(
        "launchArgs",
        "Launch arguments",
        "Additional CLI arguments passed to codex app-server on session start.",
        "",
    ),
];

const ACP: &[Field] = &[
    field("binaryPath", "Program", "Where it is, when it is not found by itself.", ""),
    field("launchArgs", "More arguments", "", ""),
];
/// An agent that the person describes.
const OTHER: &[Field] = &[
    field("binaryPath", "Program", "Its name or path.", "my-agent"),
    field("launchArgs", "Arguments", "What makes it speak ACP.", "acp"),
];

/// The accounts that are in the list without being added.
pub const ALWAYS: [&str; 3] = ["codex", "claudeAgent", "antigravity"];

/// The settings of an agent.
pub fn fields_of(driver: &str) -> &'static [Field] {
    match driver {
        "claudeAgent" => CLAUDE,
        "codex" => CODEX,
        "antigravity" => GOOGLE,
        agents::OTHER => OTHER,
        _ if agents::of(driver).is_some() => ACP,
        _ => &[],
    }
}

fn line_color() -> Color32 {
    theme::border()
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

    pub fn change_settings(&mut self, patch: Value) {
        self.ask("server.updateSettings", json!({ "patch": patch }), Topic::Action("The setting was not saved"));
    }

    pub fn settings_page(&mut self, ui: &mut Ui, area: Rect) {
        use crate::pages::Settings;
        let page = self.pages.settings;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt(("settings", page as u8)).auto_shrink(false).show(&mut inside, |ui| {
            let corner = ui.max_rect().min;
            let area = Rect::from_min_size(corner, area.size());
            let width = (area.width() - 40.0).min(848.0);
            let left = area.center().x - width / 2.0;
            let top = area.top() + 16.0;
            let bottom = match page {
                Settings::Providers => {
                    let bottom = self.accounts(ui, area);
                    self.priority_card(ui, left, width, bottom + 32.0)
                }
                Settings::General => {
                    let bottom = self.outside_card(ui, left, width, top);
                    let bottom = self.browser_card(ui, left, width, bottom + 32.0);
                    let mut bottom = self.talk_card(ui, left, width, bottom + 32.0);
                    if self.update.is_able() {
                        bottom = self.update_line(ui, left, width, bottom + 32.0);
                    }
                    self.upstream_line(ui, left, width, bottom + 32.0)
                }
                Settings::Tools => self.tool_servers_page(ui, left, width, top),
                Settings::Devices => self.machine_page(ui, left, width, top),
                Settings::Advanced => self.advanced_page(ui, left, width, top),
            };
            ui.allocate_rect(Rect::from_min_max(corner, pos2(area.right() - 16.0, bottom + 24.0)), Sense::hover());
        });
    }

    /// The accounts and the one that is chosen. Gives where they end.
    fn accounts(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let width = (area.width() - 40.0).min(848.0);
        let left = area.center().x - width / 2.0;
        let painter = ui.painter().clone();
        let checked = self.config.providers.iter().filter_map(|it| clock::parse(it["checkedAt"].as_str()?)).max();
        let words = match checked.map(|at| clock::ago(at, self.now)).as_deref() {
            None => "Check again".to_owned(),
            Some("now") => "Checked just now".to_owned(),
            Some(ago) => format!("Checked {ago} ago"),
        };
        let words = xs(theme::text()).weight(500.0).lay(&painter, &words, 160.0);
        let again = Rect::from_min_size(
            pos2(left + width - 34.0 - words.size().x, area.top() + 6.0),
            vec2(words.size().x + 20.0, 24.0),
        );
        let response = ui.interact(again, ui.scope_id().with("again"), Sense::click());
        let color = if response.hovered() { theme::text() } else { theme::muted() };
        icons::REFRESH_CW.at(&painter, again.min + vec2(0.0, 5.0), 14.0, color);
        painter.galley_with_override_text_color(again.min + vec2(20.0, 4.0), words, color);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint("Check again").clicked() {
            self.ask("server.refreshProviders", json!({}), Topic::Action("The accounts were not checked"));
        }
        let providers = shown_accounts(&self.config.providers, &self.config.settings);
        let chosen = self.pages.account.clone().filter(|id| providers.iter().any(|it| it["instanceId"] == id.as_str()));
        let chosen = chosen.or_else(|| providers.first().and_then(|it| it["instanceId"].as_str()).map(str::to_owned));
        self.pages.account.clone_from(&chosen);

        // With little room the settings of an account stand below the accounts, and not beside them.
        let below = width < 700.0;
        let side = if below { width - 2.0 } else { 271.0 };
        let top = area.top() + 38.0;
        let card = Rect::from_min_size(pos2(left, top), vec2(width, 0.0));
        let end = (area.bottom() - 6.0).max(top + 83.0 * providers.len() as f32 + 48.0).max(top + 240.0);
        let mut y = top + 1.0;
        for (place, provider) in providers.iter().enumerate() {
            let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
            // It glides when the order changes.
            let moving = egui::Id::unique(("place of an account", &id));
            let y = top + 1.0 + crate::motion::toward(ui.ctx(), moving, place as f32 * 83.0, crate::motion::FOLD);
            let row = Rect::from_min_size(pos2(card.left() + 1.0, y), vec2(side, 83.0));
            let response = ui.interact(row, ui.scope_id().with(("account", &id)), Sense::click());
            if chosen.as_ref() == Some(&id) {
                theme::fill(&painter, row.shrink2(vec2(4.0, 4.0)).translate(vec2(0.0, -0.5)), 10.0, theme::popup_row());
            }
            let (icon, color) =
                brand(provider["driver"].as_str().unwrap_or_default()).unwrap_or((icons::BOT, theme::muted()));
            icon.brand_or_icon(&painter, row.min + vec2(26.0, 22.0), 16.0, color);
            if let Some(color) = self.account_color(&id) {
                account_dot(&painter, row.min + vec2(26.0, 22.0), 16.0, color);
            }
            let name = self.config.account_name(&id);
            let title = sm(theme::text()).weight(500.0).fit(ui, row.min + vec2(48.0, 12.0), &name, side - 161.0);
            let at = row.min + vec2(56.0 + title.rect.width(), 14.0);
            let version = xs(theme::muted()).mono().fit(ui, at, &version_of(provider), 80.0);
            let dot = if needs_attention(provider) { 12.0 } else { 0.0 };
            if dot > 0.0 {
                painter.circle_filled(row.min + vec2(51.0, 43.0), 3.0, state_color(provider));
            }
            let on = provider["enabled"] == true;
            let pending = self.topics.values().any(|r| matches!(&r.topic,Topic::ProviderSwitch(key) if key==&id));
            let instance = &self.config.settings["providerInstances"][&id];
            let target = instance["enabled"].as_bool().unwrap_or(on) && instance["config"]["enabled"] != false;
            let busy = pending
                || (target != on && provider["driver"].as_str().is_some_and(|driver| agents::of(driver).is_some()));
            let (state, more) = if busy {
                (if on { "Turning off..." } else { "Turning on..." }.to_owned(), None)
            } else {
                summary(provider)
            };
            // What is wrong stands in the settings of the account too, and more than that only there.
            let words = [Some(state), more.filter(|_| dot > 0.0)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let mut job = egui::text::LayoutJob::single_section(words, xs(theme::muted()).size(12.0, 18.0).format());
            job.wrap = egui::text::TextWrapping {
                max_width: side - 106.0 - dot - if busy { 20.0 } else { 0.0 },
                max_rows: 2,
                break_anywhere: false,
                overflow_character: Some('…'),
            };
            let status = theme::label(ui, row.min + vec2(48.0 + dot, 34.0), painter.layout_job(job), theme::muted());
            theme::rule(&painter, row.left(), row.right(), row.bottom() - 1.0, line_color());
            advice_sign(ui, at + vec2(version.rect.width() + 18.0, 8.0), &id, provider);
            if busy {
                ui.put(
                    Rect::from_center_size(pos2(row.right() - 60.0, y + 41.0), vec2(14.0, 14.0)),
                    egui::Spinner::new().size(12.0).color(theme::muted()),
                );
            }
            if switch(ui, pos2(row.right() - 46.0, y + 32.0), &id, if busy { !on } else { on }).clicked() {
                if !busy {
                    self.update_account(
                        &id,
                        |instance| {
                            instance["enabled"] = (!on).into();
                            if !on && instance["config"]["enabled"] == false {
                                instance["config"]["enabled"] = true.into();
                            }
                        },
                        Topic::ProviderSwitch(id.clone()),
                    );
                }
            } else if response.clicked() || title.clicked() || version.clicked() || status.clicked() {
                self.pages.account = Some(id);
                self.pages.variable = None;
            }
        }
        y += 83.0 * providers.len() as f32;
        let row = Rect::from_min_size(pos2(card.left() + 1.0, y), vec2(side, 44.0));
        let response = ui.interact(row, ui.scope_id().with("add an account"), Sense::click());
        let color = if response.hovered() { theme::text() } else { theme::muted() };
        icons::PLUS.at(&painter, row.min + vec2(16.0, 14.0), 16.0, color);
        sm(color).at(&painter, row.min + vec2(44.0, 12.0), "Add provider");
        let adds = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        if adds {
            self.open_new_account();
        }
        let provider = providers.iter().find(|it| it["instanceId"].as_str() == chosen.as_deref());
        let middle = y + 44.0;
        let mut end = if below { middle + 1.0 } else { end };
        if let Some(provider) = provider.filter(|_| below) {
            let place = Rect::from_min_size(pos2(card.left() + 1.0, middle), vec2(side, 0.0));
            let account = ui.scope_id().with(("account below", chosen.as_deref()));
            end = ui.push_id(account, |ui| self.account_page(ui, place, provider)).inner;
        } else if let Some(provider) = provider {
            // The accounts stay beside it while the settings of one are scrolled.
            let place = Rect::from_min_max(pos2(card.left() + 273.0, top + 1.0), pos2(card.right() - 1.0, end - 1.0));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place));
            let scroll = egui::ScrollArea::vertical().id_salt(("account", chosen.as_deref())).auto_shrink(false);
            scroll.show(&mut inside, |ui| {
                let place = Rect::from_min_size(ui.max_rect().min, vec2(place.width(), 0.0));
                let bottom = self.account_page(ui, place, provider);
                ui.allocate_rect(Rect::from_min_max(place.min, pos2(place.right() - 16.0, bottom)), Sense::hover());
            });
        }
        let card = card.with_max_y(end);
        let stroke = egui::Stroke::new(1.0, theme::border());
        let line = if below {
            egui::Shape::hline(card.x_range(), middle, stroke)
        } else {
            egui::Shape::vline(card.left() + 272.0, card.y_range(), stroke)
        };
        painter.add(line);
        card.bottom()
    }

    /// Everything about one account below its name. Gives where it ends.
    fn account_page(&mut self, ui: &mut Ui, area: Rect, provider: &Value) -> f32 {
        let painter = ui.painter().clone();
        let id = provider["instanceId"].as_str().unwrap_or_default().to_owned();
        let driver = provider["driver"].as_str().unwrap_or_default().to_owned();
        let left = area.left() + 17.0;
        let right = area.right() - 16.0;
        let (icon, color) = brand(&driver).unwrap_or((icons::BOT, theme::muted()));
        icon.brand_or_icon(&painter, pos2(left + 8.0, area.top() + 31.0), 16.0, color);
        let name = self.config.account_name(&id);
        let head = sm(theme::text()).size(16.0, 24.0).weight(600.0);
        head.label(ui, pos2(left + 27.0, area.top() + 19.0), &name);
        let mut end = right;
        let known = self.config.settings["providerInstances"][&id].is_object();
        let removes = self.removes_account(&id);
        if removes || known {
            let place = square(end - 24.0, area.top() + 19.0, 24.0);
            let (icon, words) = if removes {
                (icons::TRASH_2, format!("Remove {name}"))
            } else {
                (icons::UNDO_2, format!("Reset the settings of {name}"))
            };
            if icon_button(ui, place, &words, icon, 14.0, theme::muted()).clicked() {
                self.question =
                    Some(crate::actions::Question::RemoveAccount { id: id.clone(), title: name.clone(), removes });
            }
            end -= 28.0;
        }
        if crate::warnings::advice(provider).is_some() {
            advice_sign(ui, pos2(end - 12.0, area.top() + 31.0), &format!("{id} above"), provider);
            end -= 26.0;
        }
        let version = xs(theme::muted()).mono().lay(&painter, &version_of(provider), 120.0);
        theme::label(ui, pos2(end - 2.0 - version.size().x, area.top() + 22.0), version, theme::muted());
        sm(theme::text()).weight(500.0).label(ui, pos2(left, area.top() + 68.0), "Status");
        let mut y = self.account_state(ui, pos2(left, area.top() + 94.0), area.width() - 40.0, provider) + 14.0;
        let instance = self.instance(&id, &driver);
        theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, line_color());
        let display = Field { name: "displayName", title: "Display name", about: "", usual: "" };
        self.color_choice(ui, pos2(area.right() - 276.0, y + 12.0), &id, &instance);
        y = self.setting(ui, area, y, &id, &instance, &display, &name);
        if ALWAYS.contains(&driver.as_str()) {
            theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, line_color());
            sm(theme::text()).weight(500.0).label(ui, pos2(left, y + 12.0), "Usage access");
            let about = match driver.as_str() {
                "claudeAgent" => {
                    "Reads its session history, and its sign-in to match limits to your account and ask Anthropic for your reset credits."
                }
                _ => "Reads its session history.",
            };
            let about = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, about, area.width() - 110.0);
            let height = 48.0 + about.size().y;
            theme::label(ui, pos2(left, y + 36.0), about, theme::muted());
            let on = instance["usageAccess"] == "allowed";
            if switch(ui, pos2(right - 30.0, y + height / 2.0 - 9.0), "usage access", on).clicked() {
                let answer = if on { "denied" } else { "allowed" };
                self.change_account(&id, |instance| instance["usageAccess"] = answer.into());
                self.pages.spend.forget();
            }
            y += height;
        }
        if provider["setup"]["canAuthenticate"] == true {
            head.label(ui, pos2(left, y + 26.0), "Setup");
            let place = Rect::from_min_max(pos2(left, y + 62.0), pos2(right, y + 62.0));
            y = self.sign_in_section(ui, place, y + 62.0, &id, provider);
        }
        let fields = fields_of(&driver);
        if !fields.is_empty() {
            head.label(ui, pos2(left, y + 24.0), "Runtime");
            y += 58.0;
        }
        for (place, field) in fields.iter().enumerate() {
            if place > 0 {
                theme::rule(&painter, area.left() + 1.0, area.right() - 1.0, y, line_color());
            }
            y = self.setting(ui, area, y, &id, &instance, field, field.usual);
        }
        head.label(ui, pos2(left, y + 24.0), "Environment");
        y = self.variables(ui, area, y + 58.0, &id, &instance);
        head.label(ui, pos2(left, y + 24.0), "Models");
        self.models(ui, area, y + 62.0, &id, provider) + 34.0
    }

    /// Whether the account works, and who is signed in. Gives where it ends.
    fn account_state(&self, ui: &Ui, at: egui::Pos2, width: f32, provider: &Value) -> f32 {
        let painter = ui.painter();
        let id = ui.scope_id().with(("account status", provider["instanceId"].as_str()));
        let look = xs(theme::muted()).size(12.0, 16.0);
        let mut left = at.x;
        if needs_attention(provider) {
            painter.circle_filled(at + vec2(3.0, 9.0), 3.0, state_color(provider));
            left += 12.0;
        }
        let signed_in = provider["enabled"] == true && provider["auth"]["status"] == "authenticated";
        let mail = provider["auth"]["email"].as_str().map(str::trim).filter(|mail| signed_in && !mail.is_empty());
        let (state, more) = summary(provider);
        let more = match provider["compatibilityAdvisory"]["status"].as_str().filter(|_| provider["enabled"] == true) {
            Some("broken") => Some("Incompatible".into()),
            Some("unsupported") => Some("Unsupported".into()),
            Some("graceful") => Some("Limited support".into()),
            _ => more,
        };
        let Some(mail) = mail.map(str::to_owned) else {
            let words = [Some(state), more].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let words = look.wrap(painter, &words, width - (left - at.x));
            let end = at.y + words.size().y;
            theme::selectable(ui, pos2(left, at.y), words, theme::muted(), id);
            return end;
        };
        left += look.label(ui, pos2(left, at.y), "Authenticated as").rect.width() + 4.0;
        let room = (at.x + width - left).clamp(20.0, 220.0);
        left += look.selectable(ui, pos2(left, at.y), &mail, room, id.with("email"));
        let label = auth_label(provider).map(|label| format!(" · {label}")).unwrap_or_default();
        left += look.selectable(ui, pos2(left, at.y), &label, at.x + width - left, id.with("label"));
        let Some(more) = more else { return at.y + 16.0 };
        let words = look.wrap(painter, &format!(" · {more}"), width);
        let below = words.rows.len() > 1 || left + words.size().x > at.x + width;
        let words = if below { look.wrap(painter, &more, width) } else { words };
        let place = if below { pos2(at.x, at.y + 16.0) } else { pos2(left, at.y) };
        let end = place.y + words.size().y;
        theme::selectable(ui, place, words, theme::muted(), id.with("details"));
        end
    }

    /// Takes an account out of the settings, or puts back the usual settings of one that is always there.
    pub fn remove_account(&mut self, id: &str, removes: bool) {
        let mutation = json!({ "operation": "remove", "instanceId": id });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        let failed = if removes { "The account was not removed" } else { "The settings were not reset" };
        self.pages.typing.retain(|key, _| !key.starts_with(&format!("{id}/")));
        self.ask("server.updateSettings", payload, Topic::Action(failed));
    }

    /// The color the person gave an account, to tell several of one kind apart.
    pub fn account_color(&self, id: &str) -> Option<Color32> {
        color_of(self.config.settings["providerInstances"][id]["accentColor"].as_str()?)
    }

    /// The button for the color of an account.
    fn color_choice(&mut self, ui: &mut Ui, at: egui::Pos2, id: &str, instance: &Value) {
        if let Some(color) = color_button(ui, at, id, instance["accentColor"].as_str()) {
            self.change_account(id, |instance| match color {
                Some(color) => instance["accentColor"] = color.into(),
                None => drop(instance.as_object_mut().map(|instance| instance.remove("accentColor"))),
            });
        }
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
        // The field stands below the words where both have no room in one row.
        let below = area.width() < 480.0 && !field.about.is_empty();
        let room = if below { 33.0 } else { 290.0 };
        let about = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, field.about, area.width() - room);
        let words = 36.0 + about.size().y;
        let height = if field.about.is_empty() { 53.0 } else { words + if below { 50.0 } else { 12.0 } };
        let title = if field.about.is_empty() { y + 16.0 } else { y + 12.0 };
        sm(theme::text()).weight(500.0).label(ui, pos2(left, title), field.title);
        theme::label(ui, pos2(left, y + 36.0), about, theme::muted());
        let now = if field.name == "displayName" { &instance["displayName"] } else { &instance["config"][field.name] };
        let now = now.as_str().unwrap_or_default().to_owned();
        let place = if below {
            Rect::from_min_size(pos2(left, y + words + 8.0), vec2(area.width() - 33.0, 28.0))
        } else {
            Rect::from_min_size(pos2(area.right() - 240.0, y + height / 2.0 - 14.0), vec2(224.0, 28.0))
        };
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
        theme::fill(&painter, place, 8.0, theme::popup_field());
        let look = if mono { sm(theme::text()).size(13.0, 20.0).mono() } else { sm(theme::text()) };
        let text = self.pages.typing.entry(key.to_owned()).or_insert_with(|| now.to_owned());
        let edit = egui::TextEdit::singleline(text).frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
        let inner = place.shrink2(vec2(10.0, 4.0));
        let edit = edit.password(secret).id(ui.scope_id().with(key)).font(look.format().font_id);
        let edit = ui.put(inner, edit);
        if text.is_empty() {
            theme::Type { color: theme::muted(), ..look }.within(&painter, inner.min, usual, inner.width());
        }
        theme::focus(&painter, place, 8.0, edit.has_focus());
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
        sm(theme::text()).weight(500.0).label(ui, pos2(left, top), "Variables");
        let about = "API keys, base URLs, and other per-instance CLI settings.";
        xs(theme::muted()).fit(ui, pos2(left, top + 24.0), about, area.width() - 170.0);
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
            sm(theme::text()).size(13.0, 20.0).mono().fit(ui, pos2(left, y + 4.0), &name, wide * 0.4);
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
            if icon_button(ui, cross, &format!("Remove {name}"), icons::X, 14.0, theme::muted()).clicked() {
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
                theme::fill(&painter, place, 8.0, theme::popup_field());
                let look = sm(theme::text()).size(13.0, 20.0).mono();
                // A new variable is always kept secret, so its value is not shown either.
                let edit = egui::TextEdit::singleline(text).password(usual == "value");
                let edit = edit.frame(egui::Frame::NONE).margin(egui::Margin::ZERO);
                let inner = place.shrink2(vec2(10.0, 4.0));
                let edit =
                    ui.put(inner, edit.id(ui.scope_id().with(("new variable", usual))).font(look.format().font_id));
                if text.is_empty() {
                    theme::Type { color: theme::muted(), ..look }.at(&painter, inner.min, usual);
                }
                theme::focus(&painter, place, 8.0, edit.has_focus());
            }
            let cross = square(right - 26.0, y + 2.0, 24.0);
            open &= !icon_button(ui, cross, "Forget the new variable", icons::X, 14.0, theme::muted()).clicked();
            y += 36.0;
            let fits = is_variable(&name) && !known.iter().any(|one| one["name"] == name.as_str());
            xs(theme::muted()).label(ui, pos2(left, y + 4.0), "The value is stored separately and never shown again.");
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
        let words = xs(theme::text()).weight(500.0).lay(&painter, words, 100.0);
        let all = Rect::from_min_size(pos2(left, top), words.size() + vec2(16.0, 8.0));
        let response = ui.interact(all, ui.scope_id().with("all models"), Sense::click());
        if response.hovered() {
            theme::fill(&painter, all, 6.0, theme::hover());
        }
        painter.galley(all.min + vec2(8.0, 4.0), words, theme::text());
        xs(theme::muted()).label(ui, pos2(all.right() + 8.0, top + 4.0), &count);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let slugs = models.iter().filter_map(|model| model["slug"].as_str());
            changes.extend(slugs.map(|slug| json!({ "provider": id, "model": slug, "hidden": !all_hidden })));
        }
        let mut y = top + 34.0;
        for model in &models {
            let slug = model["slug"].as_str().unwrap_or_default();
            let star = square(left + 4.0, y, 24.0);
            let favorite = self.is_favorite_model(id, slug);
            let color = if favorite { theme::warning_text() } else { tint(theme::muted(), 0.6) };
            if icon_button(ui, star, &format!("Favorite {slug}"), icons::STAR, 14.0, color).clicked() {
                self.set_favorite_model(id, slug, !favorite);
            }
            let name = model["name"].as_str().unwrap_or(slug);
            let end = xs(theme::text()).weight(500.0).fit(ui, pos2(left + 34.0, y + 4.0), name, 200.0).rect.width();
            xs(theme::muted()).mono().fit(ui, pos2(left + 42.0 + end, y + 4.0), slug, right - left - end - 100.0);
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
        self.update_account(id, change, Topic::Action("The setting was not saved"));
    }
    fn update_account(&mut self, id: &str, change: impl FnOnce(&mut Value), topic: Topic) {
        let driver = self.config.provider(id).and_then(|it| it["driver"].as_str()).unwrap_or(id).to_owned();
        let mut instance = self.instance(id, &driver);
        change(&mut instance);
        let mutation = json!({ "operation": "upsert", "instanceId": id, "instance": instance });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        self.ask("server.updateSettings", payload, topic);
    }
}

/// A button for a color, with what it opens. Gives the color that was chosen, or that there is none any more.
#[allow(clippy::option_option)]
pub fn color_button(ui: &mut Ui, at: egui::Pos2, id: &str, now: Option<&str>) -> Option<Option<String>> {
    let now = now.and_then(color_of);
    let place = square(at.x, at.y, 28.0);
    let response = ui.interact(place, ui.scope_id().with("account color"), Sense::click());
    if let Some(color) = now {
        theme::fill(ui.painter(), place.shrink(2.0), 6.0, color);
    } else {
        if response.hovered() {
            theme::fill(ui.painter(), place, 8.0, theme::hover());
        }
        icons::PLUS.draw(ui.painter(), place.center(), 16.0, theme::muted());
    }
    let known = egui::Id::unique(("account color", id));
    let words = if now.is_some() { "Change accent color" } else { "Add accent color" };
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(words);
    if response.clicked() {
        // It begins with the color that is there, and not with one that was looked at before.
        ui.data_mut(|data| data.remove::<egui::ecolor::HsvaGamma>(known));
        ui.data_mut(|data| data.remove::<String>(known.with("typed")));
    }
    let menu = egui::Popup::menu(&response).frame(crate::title_menu::frame().inner_margin(0));
    let menu = menu.gap(6.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let mut chosen = None;
    menu.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(color) = color_field(ui, known, now.unwrap_or(rgb(0x2563eb))) {
            chosen = Some(Some(name_of(color)));
            ui.close();
        }
        if now.is_some() {
            let (row, response) = ui.allocate_exact_size(vec2(224.0, 32.0), Sense::click());
            let lit = response.hovered();
            theme::row(ui.painter(), row.shrink(4.0), 8.0, lit);
            icons::X.at(ui.painter(), row.min + vec2(12.0, 9.0), 14.0, theme::row_icon(lit));
            sm(theme::row_small(lit)).at(ui.painter(), row.min + vec2(34.0, 6.0), "Clear color");
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                chosen = Some(None);
                ui.close();
            }
        }
    });
    chosen
}

/// The color of an account at the corner of its icon.
pub fn account_dot(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let at = center + egui::Vec2::splat(size * 0.42);
    painter.circle_filled(at, size * 0.28 + 1.0, theme::canvas());
    painter.circle_filled(at, size * 0.28, color);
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

fn auth_label(provider: &Value) -> Option<&str> {
    let auth = &provider["auth"];
    if auth["type"] == "customEndpoint" {
        return Some("Custom API endpoint");
    }
    auth["label"].as_str().or_else(|| auth["type"].as_str())
}

/// How an account stands, in the words of the web app, and more about it when something is wrong.
fn summary(provider: &Value) -> (String, Option<String>) {
    let message = provider["message"].as_str().map(str::to_owned);
    let or = |words: &str| Some(message.clone().unwrap_or_else(|| words.to_owned()));
    let status = provider["status"].as_str().unwrap_or_default();
    let auth = provider["auth"]["status"].as_str().unwrap_or("unknown");
    let label = auth_label(provider).map(|label| format!(" · {label}")).unwrap_or_default();
    let installed = provider["installed"] == true;
    let (state, more) = if provider["enabled"] != true || status == "disabled" {
        ("Disabled", or("This provider is installed but disabled for new sessions in Slop Factory."))
    } else if status.is_empty() || (!installed && status == "warning" && auth == "unknown") {
        ("Checking provider status", message)
    } else if !installed {
        ("Not found", or("CLI not detected on PATH."))
    } else if auth == "unauthenticated" {
        return (format!("Not authenticated{label}"), message);
    } else if status == "warning" {
        ("Needs attention", or("The provider is installed, but the server could not fully verify it."))
    } else if status == "error" {
        ("Unavailable", or("The provider failed its startup checks."))
    } else if auth == "authenticated" {
        return (format!("Authenticated{label}"), message);
    } else {
        ("Available", message)
    };
    (state.to_owned(), more)
}

fn needs_attention(provider: &Value) -> bool {
    provider["enabled"] == true && matches!(provider["status"].as_str(), Some("warning" | "error") | None)
}

/// The accounts of the Settings page: those of the order as they stand in it.
fn shown_accounts(providers: &[Value], settings: &Value) -> Vec<Value> {
    let mut all = known_accounts(providers, settings);
    crate::order::sort(&mut all, providers, settings);
    all
}

/// The accounts in the order of the web app: those of Codex, of Claude, and of others that are on. The usual one of
/// an agent stands before the others of it, which keep the order in which they were added.
pub fn known_accounts(providers: &[Value], settings: &Value) -> Vec<Value> {
    let own = settings["providerInstances"].as_object();
    let known = |id: &str| providers.iter().find(|it| it["instanceId"] == id).cloned();
    let mut all: Vec<Value> = Vec::new();
    for driver in ALWAYS {
        let name = crate::order::name_of(driver);
        let others = own.into_iter().flatten().filter(|(id, one)| *id != driver && one["driver"] == driver);
        for id in std::iter::once(driver).chain(others.map(|(id, _)| id.as_str())) {
            let one = &settings["providerInstances"][id];
            let missing = json!({
                "instanceId": id, "driver": driver, "enabled": one["enabled"] != false,
                "displayName": one["displayName"].as_str().unwrap_or(if id == driver { name } else { id }),
            });
            all.push(known(id).unwrap_or(missing));
        }
    }
    let more = providers.iter().filter(|it| it["enabled"] == true || it["installed"] == true);
    let more: Vec<Value> =
        more.filter(|it| all.iter().all(|one| one["instanceId"] != it["instanceId"])).cloned().collect();
    all.extend(more);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_stand_in_the_order_of_the_web_app() {
        let provider = |id: &str, driver: &str| json!({ "instanceId": id, "driver": driver, "enabled": true });
        let providers = [provider("claudeAgent", "claudeAgent"), provider("work", "codex"), provider("codex", "codex")];
        let settings = json!({ "providerInstances": {
            "work": { "driver": "codex" }, "new": { "driver": "claudeAgent", "displayName": "New" },
        } });
        let all = shown_accounts(&providers, &settings);
        let ids: Vec<_> = all.iter().filter_map(|it| it["instanceId"].as_str()).collect();
        assert_eq!(ids, ["codex", "work", "claudeAgent", "new", "antigravity"]);
        assert_eq!(all[3]["displayName"], "New");
        assert_eq!(summary(&all[3]).0, "Checking provider status");
    }

    #[test]
    fn an_account_says_how_it_stands() {
        let of = |status: &str, auth: &str, installed: bool| json!({ "enabled": true, "installed": installed, "status": status, "auth": { "status": auth, "label": "Pro" } });
        assert_eq!(summary(&of("ready", "authenticated", true)).0, "Authenticated · Pro");
        assert_eq!(summary(&of("error", "unauthenticated", true)).0, "Not authenticated · Pro");
        assert_eq!(summary(&of("error", "unknown", false)).1.as_deref(), Some("CLI not detected on PATH."));
        assert_eq!(summary(&json!({ "enabled": false })).0, "Disabled");
    }

    #[test]
    fn hidden_models_and_names_of_variables() {
        let settings = json!({ "providerModelPreferences": { "codex": { "hiddenModels": ["a", "b"] } } });
        assert_eq!(hidden_models(&settings, "codex"), ["a", "b"]);
        assert!(hidden_models(&settings, "claudeAgent").is_empty());
        assert!(is_variable("API_KEY2") && !is_variable("2A") && !is_variable("A-B") && !is_variable(""));
    }
}
