//! The window that adds an account: which agent, its name, how it is started. One whose program is missing is
//! installed first, and most go on to their sign-in at once.

use crate::accounts::{ALWAYS, Field, fields_of};
use crate::app::{App, Topic};
use crate::bar::icon_button;
use crate::composer::{brand, take_shortcut};
use crate::keyboard::field_id;
use crate::pages::Sheet;
use crate::palette::sheet_frame;
use crate::reader::Hint;
use crate::signin::{Look, is_signed_in, line_field, wide_button};
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use serde_json::{Map, Value, json};
use slop_factory_server::agents::{self, Agent};
use std::collections::BTreeMap;

const STEPS: [&str; 3] = ["Provider", "Identity", "Config"];
const WIDE: f32 = 768.0;

/// What was written for one agent. Choosing another one does not lose it.
#[derive(Clone)]
struct Draft {
    label: String,
    /// The id, once the person wrote one.
    id: Option<String>,
    color: Option<String>,
    config: BTreeMap<&'static str, String>,
}

pub struct NewAccount {
    step: usize,
    agent: usize,
    drafts: Vec<Draft>,
    /// The person tried to go on with an id that does not fit.
    tried: bool,
    saving: bool,
    /// The account is there, and its sign-in is on the screen.
    pub created: Option<String>,
    /// A field of this step takes the keyboard.
    fresh: bool,
}

impl NewAccount {
    fn new() -> Self {
        let draft = |name: &str| Draft { label: name.into(), id: None, color: None, config: BTreeMap::new() };
        NewAccount {
            step: 0,
            agent: 0,
            drafts: agents::ALL.iter().map(|agent| draft(agent.name)).collect(),
            tried: false,
            saving: false,
            created: None,
            fresh: false,
        }
    }

    fn agent(&self) -> &'static Agent {
        &agents::ALL[self.agent]
    }

    fn draft(&self) -> &Draft {
        &self.drafts[self.agent]
    }

    fn id(&self, taken: &[String]) -> String {
        let Agent { driver, name, .. } = self.agent();
        let draft = self.draft();
        draft.id.clone().unwrap_or_else(|| free_id(driver, if draft.label == *name { "" } else { &draft.label }, taken))
    }

    /// The account as the settings keep it.
    fn instance(&self, id: &str) -> Value {
        let driver = self.agent().driver;
        let draft = self.draft();
        let mut config: Map<String, Value> = draft
            .config
            .iter()
            .map(|(name, text)| ((*name).to_owned(), text.trim()))
            .filter(|(_, text)| !text.is_empty())
            .map(|(name, text)| (name, text.into()))
            .collect();
        if driver == "codex" {
            config.insert("setupMode".into(), "existing".into());
        }
        // The first account owns the usual folder, so one without its own would replace that sign-in. The shadow home
        // of Codex holds only the sign-in, so that threads can go on with either account.
        let own = match driver {
            "codex" => Some(("shadowHomePath", "~/.codex-")),
            "claudeAgent" => Some(("homePath", "~/.claude-")),
            _ => None,
        };
        if let Some((field, start)) =
            own.filter(|(field, _)| !["homePath", field].iter().any(|it| config.contains_key(*it)))
        {
            config.insert(field.into(), format!("{start}{id}").into());
        }
        let mut instance = json!({ "driver": driver, "enabled": true });
        if !draft.label.trim().is_empty() {
            instance["displayName"] = draft.label.trim().into();
        }
        if let Some(color) = &draft.color {
            instance["accentColor"] = color.as_str().into();
        }
        if !config.is_empty() {
            instance["config"] = config.into();
        }
        instance
    }

    /// Whether something without which it cannot start is not written yet.
    fn lacks_program(&self) -> bool {
        self.agent().driver == agents::OTHER
            && self.draft().config.get("binaryPath").is_none_or(|text| text.trim().is_empty())
    }

    fn go(&mut self, step: usize) {
        (self.step, self.fresh) = (step, true);
    }
}

/// An id made of the agent and the name, which no other account has.
fn free_id(driver: &str, label: &str, taken: &[String]) -> String {
    let mut slug = String::new();
    for letter in label.trim().to_lowercase().chars() {
        if letter.is_ascii_lowercase() || letter.is_ascii_digit() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug: String = slug.trim_end_matches('_').chars().take(48).collect();
    let base = if slug.is_empty() { driver.to_owned() } else { format!("{driver}_{slug}") };
    let others = (2..).map(|number| format!("{base}_{number}"));
    std::iter::once(base.clone()).chain(others).find(|id| !taken.contains(id)).unwrap_or(base)
}

fn id_problem(id: &str, taken: &[String]) -> Option<String> {
    let fits = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
    if id.is_empty() {
        Some("Instance ID is required.".into())
    } else if id.len() > 64 {
        Some("Instance ID must be 64 characters or fewer.".into())
    } else if !id.starts_with(|letter: char| letter.is_ascii_alphabetic()) || !id.chars().all(fits) {
        Some("Instance ID must start with a letter and use only letters, digits, '-', or '_'.".into())
    } else if taken.iter().any(|known| known == id) {
        Some(format!("An instance named '{id}' already exists."))
    } else {
        None
    }
}

/// A line with a title and words, for something of this width at its right. Gives its middle and where it ends.
fn row(ui: &Ui, area: Rect, y: f32, title: &str, about: &str, problem: Option<&str>) -> (f32, f32) {
    let painter = ui.painter();
    sm(theme::text()).weight(500.0).label(ui, pos2(area.left(), y + 12.0), title);
    let words = xs(theme::muted()).size(12.0, 18.0).wrap(painter, about, area.width() - 260.0);
    let mut height = 48.0 + words.size().y;
    theme::label(ui, pos2(area.left(), y + 35.0), words, theme::muted());
    if let Some(problem) = problem {
        let words = xs(theme::error_text()).size(12.0, 18.0).wrap(painter, problem, area.width() - 260.0);
        theme::label(ui, pos2(area.left(), y + height - 11.0), words.clone(), theme::error_text());
        height += words.size().y + 4.0;
    }
    (y + height / 2.0, y + height)
}

impl App {
    pub fn open_new_account(&mut self) {
        self.look_for_agents();
        self.new_account = Some(NewAccount::new());
    }

    /// The ids that a new account cannot have. The usual ones belong to accounts that are there without settings.
    fn taken_ids(&self) -> Vec<String> {
        let own = self.config.settings["providerInstances"].as_object();
        let own = own.into_iter().flat_map(|all| all.keys().cloned());
        ALWAYS.iter().map(|driver| (*driver).to_owned()).chain(own).collect()
    }

    fn create_account(&mut self, sign_in: bool) {
        let taken = self.taken_ids();
        let Some(new) = &mut self.new_account else { return };
        let id = new.id(&taken);
        if new.saving || new.created.is_some() || id_problem(&id, &taken).is_some() {
            return;
        }
        new.saving = true;
        let mutation = json!({ "operation": "create", "instanceId": id, "instance": new.instance(&id) });
        let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
        self.ask("server.updateSettings", payload, Topic::AccountAdded { id, sign_in });
    }

    pub fn hear_new_account(&mut self, id: String, sign_in: bool, outcome: Result<Value, String>) {
        if let Err(problem) = outcome {
            if let Some(new) = &mut self.new_account {
                new.saving = false;
            }
            self.say(format!("The account was not added. {problem}"));
            return;
        }
        self.pages.account = Some(id.clone());
        match &mut self.new_account {
            Some(new) if sign_in => {
                new.saving = false;
                new.created = Some(id.clone());
                new.go(2);
                self.sign_in_soon(&id);
            }
            new => {
                let agent = new.take().map_or("The agent", |new| new.agent().name);
                self.say(format!("{agent} was added."));
            }
        }
    }

    /// Goes on to the sign-in of the usual account while nobody is signed in to it, or adds another one for it.
    fn sign_in_to_new(&mut self) {
        let Some(new) = &mut self.new_account else { return };
        let driver = new.agent().driver;
        let usual = self.config.provider(driver).filter(|_| ALWAYS.contains(&driver));
        // Those of Google all have the same sign-in.
        let waits = usual.is_some_and(|it| !is_signed_in(it, &Value::Null)) || driver == "antigravity";
        if !waits {
            return self.create_account(true);
        }
        new.created = Some(driver.to_owned());
        self.pages.account = Some(driver.to_owned());
        self.sign_in_soon(driver);
    }

    pub fn new_account_window(&mut self, ui: &mut Ui) {
        if self.sheet != Some(Sheet::Settings) {
            self.new_account = None;
        }
        // It is put back at the end, unless it is closed.
        let Some(mut new) = self.new_account.take() else { return };
        let busy = egui::Popup::is_any_open(ui.ctx()) || self.question.is_some();
        let mut close = !busy && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Escape));
        let taken = self.taken_ids();
        let id = new.id(&taken);
        let problem = id_problem(&id, &taken);
        let agent = new.agent();
        let missing = agent.driver != agents::OTHER && self.is_agent_missing(agent.driver);
        let installing = self.is_agent_installing(agent.driver);
        let mut create = None;
        let height = ui.ctx().data(|data| data.get_temp(egui::Id::unique("new account height"))).unwrap_or(420.0_f32);
        crate::pages::to_front(ui.ctx(), "new account");
        let modal = egui::Modal::new(egui::Id::unique("new account")).frame(sheet_frame(16));
        let shown = modal.backdrop_color(crate::palette::scrim()).show(ui.ctx(), |ui| {
            let wide = WIDE.min(ui.ctx().content_rect().width() - 40.0);
            crate::room::dialog(ui, vec2(wide, height), |ui, rect| {
                let painter = ui.painter().clone();
                let left = rect.left() + 24.0;
                sm(theme::text()).size(20.0, 26.0).weight(600.0).label(
                    ui,
                    pos2(left, rect.top() + 24.0),
                    "Add provider",
                );
                let cross = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 10.0), vec2(28.0, 28.0));
                close |= icon_button(ui, cross, "Close", icons::X, 16.0, theme::muted()).clicked();
                let bar = Rect::from_min_size(pos2(left, rect.top() + 64.0), vec2(wide - 48.0, 44.0));
                if let Some(step) =
                    steps(ui, bar, new.step, new.created.is_none() && !new.saving && !missing && !installing)
                {
                    if step > 1 && new.step < 2 && problem.is_some() {
                        new.tried = true;
                        new.go(1);
                    } else {
                        new.go(step);
                    }
                }
                theme::rule(&painter, rect.left(), rect.right(), rect.top() + 120.0, theme::border());
                let area =
                    Rect::from_min_max(pos2(left + 16.0, rect.top() + 136.0), pos2(rect.right() - 40.0, rect.bottom()));
                let bottom = if let Some(id) = new.created.clone() {
                    let missing = json!({ "instanceId": id, "driver": agent.driver, "enabled": true });
                    let provider = self.config.provider(&id).cloned().unwrap_or(missing);
                    self.sign_in_section(ui, area, area.top(), &id, &provider).max(area.top() + 160.0)
                } else {
                    match new.step {
                        0 => self.agent_step(ui, area.with_min_x(left).with_max_x(rect.right() - 24.0), &mut new),
                        1 => identity_step(ui, area, &mut new, &id, problem.as_deref()),
                        _ => config_step(ui, area, &mut new),
                    }
                } + 16.0;
                theme::rule(&painter, rect.left(), rect.right(), bottom, theme::border());
                let (line, right) = (bottom + 16.0, rect.right() - 24.0);
                let free = !new.saving;
                if let Some(id) = &new.created {
                    let provider = self.config.provider(id).cloned().unwrap_or_default();
                    let signed_in = is_signed_in(&provider, &Value::Null);
                    let (words, look) = if signed_in { ("Done", Look::Main) } else { ("Skip for now", Look::Outline) };
                    close |= wide_button(ui, right, line, words, "finish", look, true).0;
                } else {
                    let can_install = agent.install_here().is_some();
                    let signs_in = new.step == 0 && agent.driver != agents::OTHER && !missing && !installing;
                    let sign_in = format!("Sign in to {}", agent.name);
                    let (words, name) = match new.step {
                        0 if installing => ("Installing...", "install it"),
                        0 if missing && can_install => ("Install", "install it"),
                        0 if missing => ("Open its page", "open its page"),
                        0 if new.saving => ("Adding...", "sign in to it"),
                        0 if signs_in => (&*sign_in, "sign in to it"),
                        0 | 1 => ("Next", "next"),
                        _ if new.saving => ("Adding...", "add it"),
                        _ => ("Add", "add it"),
                    };
                    let free = free && !installing && (new.step < 2 || !new.lacks_program());
                    let (mut on, mut end) = wide_button(ui, right, line, words, name, Look::Main, free);
                    if new.step == 1 && !busy && ui.input_mut(|input| take_shortcut(input, Modifiers::NONE, Key::Enter))
                    {
                        on = true;
                    }
                    if new.step == 0 && (missing || installing) {
                        if on && can_install {
                            self.install_agent(agent);
                        } else if on {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(agent.page));
                        }
                        on = false;
                    }
                    if signs_in {
                        if on {
                            create = Some(true);
                        }
                        let words = "Configure manually";
                        (on, end) = wide_button(ui, end - 8.0, line, words, "configure it", Look::Outline, free);
                    }
                    let (words, look) = if new.step == 0 { ("Cancel", Look::Quiet) } else { ("Back", Look::Outline) };
                    let back = wide_button(ui, end - 8.0, line, words, "back", look, !new.saving).0;
                    match new.step {
                        0 => close |= back,
                        step if back => new.go(step - 1),
                        _ => {}
                    }
                    match new.step {
                        1 if on && problem.is_some() => {
                            new.tried = true;
                            // Enter took the keyboard from it.
                            let field = field_id(ui, "account id");
                            ui.memory_mut(|memory| memory.request_focus(field));
                        }
                        0 | 1 if on => new.go(new.step + 1),
                        2 if on => create = Some(false),
                        _ => {}
                    }
                }
                let height = line + 44.0 - rect.top();
                if (height - rect.height()).abs() > 0.5 {
                    ui.ctx().data_mut(|data| data.insert_temp(egui::Id::unique("new account height"), height));
                    ui.ctx().request_repaint();
                }
            });
        });
        close |= shown.backdrop_response.clicked() && !busy;
        if !close {
            self.new_account = Some(new);
            match create {
                Some(true) => self.sign_in_to_new(),
                Some(false) => self.create_account(false),
                None => {}
            }
        }
    }

    /// Which agent the account is for. The program of a pale one is not here yet.
    fn agent_step(&self, ui: &mut Ui, area: Rect, new: &mut NewAccount) -> f32 {
        const HIGH: f32 = 42.0;
        const GAP: f32 = 8.0;
        let painter = ui.painter().clone();
        let columns = if area.width() < 560.0 { 2 } else { 3 };
        let wide = (area.width() - GAP * (columns - 1) as f32) / columns as f32;
        for (place, agent) in agents::ALL.iter().enumerate() {
            let (column, line) = ((place % columns) as f32, (place / columns) as f32);
            let at = area.min + vec2(column * (wide + GAP), line * (HIGH + GAP));
            let tile = Rect::from_min_size(at, vec2(wide, HIGH));
            let response = ui.interact(tile, ui.scope_id().with(("agent", agent.driver)), Sense::click());
            let on = new.agent == place;
            let cap = theme::controls(&painter).0;
            crate::key::key(ui, &response, tile, 10.0, if on { cap.blend(theme::popup_row()) } else { cap });
            if on {
                theme::outline_of(&painter, tile, 10.0, 2.0, theme::primary());
            }
            let missing = agent.driver != agents::OTHER && self.is_agent_missing(agent.driver);
            let pale = |color| if missing && !on { tint(color, 0.55) } else { color };
            let (icon, color) = brand(agent.driver).unwrap_or((icons::BOT, theme::muted()));
            icon.brand_or_icon(&painter, tile.left_center() + vec2(20.0, 0.0), 16.0, pale(color));
            let words = sm(pale(theme::text())).weight(500.0);
            words.within(&painter, tile.min + vec2(40.0, 11.0), agent.name, wide - 72.0);
            crate::keyboard::named(ui, &response, agent.name);
            let mark = tile.right_center() - vec2(20.0, 0.0);
            if self.is_agent_installing(agent.driver) {
                let place = Rect::from_center_size(mark, vec2(16.0, 16.0));
                egui::Spinner::new().color(theme::muted()).paint_at(ui, place);
            } else if on {
                painter.circle_filled(mark, 9.0, theme::primary());
                icons::CHECK.draw(&painter, mark, 11.0, theme::on_primary());
            }
            let response = response.hint(agent.about);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !new.saving {
                (new.agent, new.tried) = (place, false);
            }
        }
        let lines = agents::ALL.len().div_ceil(columns) as f32;
        let bottom = area.top() + lines * (HIGH + GAP) - GAP;
        let Agent { driver, name, .. } = *new.agent();
        if let Some(problem) = self.agent_problem(driver) {
            let words = xs(theme::error_text()).size(12.0, 18.0).wrap(&painter, problem, area.width());
            theme::label(ui, pos2(area.left(), bottom + 12.0), words.clone(), theme::error_text());
            return bottom + 12.0 + words.size().y;
        }
        let command = new.agent().install_here().filter(|_| self.is_agent_missing(driver));
        if let Some(command) = command {
            // What is about to run on the computer can be read first.
            let look = xs(theme::muted()).mono();
            look.fit(ui, pos2(area.left(), bottom + 14.0), command, area.width());
            return bottom + 32.0;
        }
        let mut others = self.config.providers.iter();
        let several = matches!(driver, "codex" | "claudeAgent");
        if !several || !others.any(|it| it["driver"] == driver && it["auth"]["status"] == "authenticated") {
            return bottom;
        }
        let note = Rect::from_min_size(pos2(area.left(), bottom + 8.0), vec2(area.width(), 46.0));
        theme::fill(&painter, note, 10.0, tint(theme::info(), 0.06));
        theme::outline(&painter, note, 10.0, tint(theme::info(), 0.32));
        icons::INFO.at(&painter, note.min + vec2(14.0, 15.0), 16.0, theme::info_text());
        let words = format!("We do not recommend managing multiple {name} accounts in Slop Factory.");
        sm(theme::muted()).fit(ui, note.min + vec2(38.0, 13.0), &words, note.width() - 50.0);
        note.bottom()
    }
}

/// Where the person is, and the way back. Gives another step that was clicked.
fn steps(ui: &Ui, bar: Rect, now: usize, on: bool) -> Option<usize> {
    let painter = ui.painter();
    theme::fill(painter, bar, 10.0, theme::popup_card());
    let wide = (bar.width() - 12.0) / 3.0;
    let mut chosen = None;
    for (step, name) in STEPS.into_iter().enumerate() {
        let place = Rect::from_min_size(bar.min + vec2(6.0 + step as f32 * wide, 5.0), vec2(wide, 34.0));
        let response = ui.interact(place, ui.scope_id().with(("step", name)), Sense::click());
        if step == now {
            theme::fill(painter, place, 8.0, theme::popup_control());
        }
        let mark = place.left_center() + vec2(18.0, 0.0);
        if step < now {
            painter.circle_filled(mark, 11.0, theme::primary());
            icons::CHECK.draw(painter, mark, 13.0, theme::on_primary());
        } else {
            let color = if step == now { theme::primary() } else { theme::muted() };
            painter.circle_filled(mark, 11.0, tint(color, 0.3));
            let words = xs(theme::text()).weight(600.0).lay(painter, &(step + 1).to_string(), 20.0);
            painter.galley(mark - words.size() / 2.0, words, theme::text());
        }
        let color = if step == now || response.hovered() { theme::text() } else { theme::muted() };
        sm(color).weight(500.0).at(painter, place.min + vec2(36.0, 7.0), name);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && on && step != now {
            chosen = Some(step);
        }
    }
    chosen
}

fn identity_step(ui: &mut Ui, area: Rect, new: &mut NewAccount, id: &str, problem: Option<&str>) -> f32 {
    let driver = new.agent().driver;
    let fresh = std::mem::take(&mut new.fresh);
    let draft = &mut new.drafts[new.agent];
    let place = |middle: f32| Rect::from_min_size(pos2(area.right() - 224.0, middle - 14.0), vec2(224.0, 28.0));
    let (middle, y) = row(ui, area, area.top(), "Label", "Shown in the provider list.", None);
    let label = field_id(ui, "account label");
    let edit = line_field(ui, place(middle), label, &mut draft.label, "e.g. Work", false);
    if fresh {
        edit.request_focus();
    }
    let problem = problem.filter(|_| new.tried);
    let (middle, y) = row(ui, area, y, "Instance ID", "Letters, digits, '-', or '_'.", problem);
    let mut typed = id.to_owned();
    let edit = line_field(ui, place(middle), field_id(ui, "account id"), &mut typed, &format!("{driver}_work"), false);
    if problem.is_some() {
        theme::outline(ui.painter(), place(middle), 8.0, tint(theme::error(), 0.7));
    }
    if edit.changed() {
        draft.id = Some(typed);
    }
    let (middle, y) = row(ui, area, y, "Accent color", "Optional marker shown in the picker.", None);
    let button = pos2(area.right() - 28.0, middle - 14.0);
    if let Some(color) = crate::accounts::color_button(ui, button, "new account", draft.color.as_deref()) {
        draft.color = color;
    }
    y
}

fn config_step(ui: &mut Ui, area: Rect, new: &mut NewAccount) -> f32 {
    let driver = new.agent().driver;
    new.fresh = false;
    let draft = &mut new.drafts[new.agent];
    let mut y = area.top();
    for Field { name, title, about, usual } in fields_of(driver) {
        let (middle, next) = row(ui, area, y, title, about, None);
        let place = Rect::from_min_size(pos2(area.right() - 224.0, middle - 14.0), vec2(224.0, 28.0));
        let text = draft.config.entry(name).or_default();
        line_field(ui, place, field_id(ui, &format!("account {driver} {name}")), text, usual, false);
        y = next;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;

    fn place(driver: &str) -> usize {
        agents::ALL.iter().position(|agent| agent.driver == driver).unwrap()
    }

    #[test]
    fn a_new_account_gets_an_id_that_is_free() {
        let taken = ["codex".to_owned(), "codex_work".to_owned(), "claudeAgent".to_owned()];
        assert_eq!(free_id("codex", "", &taken), "codex_2");
        assert_eq!(free_id("codex", " Work! ", &taken), "codex_work_2");
        assert_eq!(free_id("claudeAgent", "Zu Hause (neu)", &taken), "claudeAgent_zu_hause_neu");
        assert_eq!(id_problem("codex", &taken).as_deref(), Some("An instance named 'codex' already exists."));
        assert!(id_problem("2a", &taken).is_some() && id_problem("a b", &taken).is_some());
        assert_eq!(id_problem("a-b_2", &taken), None);
    }

    #[test]
    fn an_account_is_added_and_goes_on_to_its_sign_in() {
        let (mut app, mut wire) = fake::window();
        app.config.settings = json!({ "providerInstances": { "codex_2": { "driver": "codex" } } });
        app.sheet = Some(Sheet::Settings);
        app.open_new_account();
        app.new_account.as_mut().unwrap().agent = place("codex");
        app.create_account(true);
        app.create_account(true);
        let (id, payload) = wire.asked("server.updateSettings");
        let mutation = &payload["providerInstanceMutation"];
        assert_eq!((&mutation["operation"], &mutation["instanceId"]), (&json!("create"), &json!("codex_3")));
        let config = json!({ "setupMode": "existing", "shadowHomePath": "~/.codex-codex_3" });
        assert_eq!(mutation["instance"]["config"], config);
        app.finish(id, Err("No.".into()));
        assert!(!app.new_account.as_ref().unwrap().saving);
        app.create_account(true);
        let (id, _) = wire.asked("server.updateSettings");
        app.finish(id, Ok(json!({})));
        assert_eq!(app.new_account.as_ref().unwrap().created.as_deref(), Some("codex_3"));
        assert_eq!(app.pages.account.as_deref(), Some("codex_3"));
    }

    #[test]
    fn each_new_account_has_its_own_sign_in() {
        let mut new = NewAccount::new();
        new.agent = place("codex");
        new.drafts[new.agent].config.insert("homePath", "~/.codex-work".into());
        assert_eq!(new.instance("a")["config"], json!({ "setupMode": "existing", "homePath": "~/.codex-work" }));
        new.agent = place("claudeAgent");
        assert_eq!(new.instance("claude_2")["config"], json!({ "homePath": "~/.claude-claude_2" }));
        new.drafts[new.agent].config.insert("homePath", " ~/.mine ".into());
        assert_eq!(new.instance("claude_2")["config"], json!({ "homePath": "~/.mine" }));
        new.agent = place("qwen");
        assert_eq!(new.id(&[]), "qwen");
        assert_eq!(new.instance("qwen"), json!({ "driver": "qwen", "enabled": true, "displayName": "Qwen" }));
        new.agent = place(agents::OTHER);
        assert!(new.lacks_program());
        new.drafts[new.agent].config.insert("binaryPath", "mine".into());
        assert!(!new.lacks_program());
    }

    #[test]
    fn a_first_sign_in_adds_no_second_account() {
        let (mut app, mut wire) = fake::window();
        let account =
            |driver: &str, auth: &str| json!({ "instanceId": driver, "driver": driver, "auth": { "status": auth } });
        app.config.providers = vec![account("codex", "unauthenticated"), account("claudeAgent", "authenticated")];
        app.sheet = Some(Sheet::Settings);
        app.open_new_account();
        app.new_account.as_mut().unwrap().agent = place("codex");
        app.sign_in_to_new();
        assert_eq!(app.new_account.as_ref().unwrap().created.as_deref(), Some("codex"));
        app.open_new_account();
        app.new_account.as_mut().unwrap().agent = place("claudeAgent");
        app.sign_in_to_new();
        let (_, payload) = wire.asked("server.updateSettings");
        assert_eq!(payload["providerInstanceMutation"]["instanceId"], "claudeAgent_2");
    }
}
