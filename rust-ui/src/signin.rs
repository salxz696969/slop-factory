//! Signing in to an account and out of it, in the settings. The server does it with the program of the agent, and
//! tells what to show meanwhile. As `ProviderAuthenticationSection.tsx`. A key or a code stays in its field until
//! the server took it; it is never written down, and no error or log names it.

use crate::actions::Question;
use crate::app::{App, Topic};
use crate::composer::button;
use crate::keyboard::field_id;
use crate::pages::Sheet;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, xs};
use eframe::egui::{self, Key, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What the window knows of the sign-in of one account.
#[derive(Default)]
struct SignIn {
    /// As the server tells it.
    state: Option<Value>,
    /// Why the server does not tell it.
    refused: Option<String>,
    /// Why the last button did nothing.
    problem: Option<String>,
    /// The way to sign in that was chosen. Empty is the usual one.
    method: String,
    /// A key or a code, for the question it was typed for.
    typed: String,
    typed_for: String,
    /// A button was pressed and has no answer yet.
    pending: bool,
    /// The page opens by itself as soon as it is known, because the person just asked to sign in.
    opens: bool,
}

#[derive(Default)]
pub struct SignIns {
    all: HashMap<String, SignIn>,
    /// The account of `/login`, whose sign-in begins as soon as its state is known.
    wanted: Option<String>,
}

impl SignIns {
    /// A new connection asks again.
    pub fn start_over(&mut self) {
        for one in self.all.values_mut() {
            (one.refused, one.state, one.pending) = (None, None, false);
        }
    }
}

fn part<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

fn is_active(state: &Value) -> bool {
    matches!(part(state, "phase"), "starting" | "waiting" | "verifying")
}

/// The page to sign in on. Anything that is no page of the web is never opened.
fn page_of(state: &Value) -> Option<&str> {
    let asked = &state["interaction"];
    let page = asked["url"].as_str().or_else(|| state["authorizationUrl"].as_str())?;
    let parsed = url::Url::parse(page).ok()?;
    (matches!(parsed.scheme(), "https" | "http") && parsed.has_host()).then_some(page)
}

/// Whether the person can bring back a code or an address from that page.
fn takes_code(state: &Value) -> bool {
    let asked = &state["interaction"];
    page_of(state).is_some() && (asked.is_null() || (asked["type"] == "browser" && asked["acceptsCallback"] == true))
}

/// Whether the account is signed in, as the last look at it and the last try to sign in say.
pub fn is_signed_in(provider: &Value, state: &Value) -> bool {
    match provider["auth"]["status"].as_str() {
        Some("authenticated") => true,
        Some("unknown") => state["phase"] == "succeeded",
        _ => false,
    }
}

/// What stands below "Account" when nobody is signed in or somebody is signing in.
fn description(state: &Value, signed_in: bool, machine: &str) -> String {
    let own = state["message"].as_str();
    let words = match part(state, "phase") {
        "starting" => own.unwrap_or("Starting sign-in…"),
        "waiting" | "verifying" => match state["interaction"]["type"].as_str() {
            None => own.unwrap_or("Checking your account…"),
            Some("credentials") => "Enter your credentials below.",
            Some(_) if state["phase"] == "verifying" => "Checking your account…",
            Some("terminal") => "Finish signing in in the terminal.",
            Some(_) => "Finish signing in in your browser.",
        },
        _ if signed_in => "Signed in.",
        _ => return format!("Sign in on {machine}."),
    };
    words.to_owned()
}

/// A button as high as a field, ending at `right`. Gives whether it was clicked, and where it begins.
pub fn wide_button(ui: &mut Ui, right: f32, top: f32, words: &str, name: &str, look: Look, on: bool) -> (bool, f32) {
    let width = sm(theme::text()).weight(500.0).lay(ui.painter(), words, 260.0).size().x + 22.0;
    let place = Rect::from_min_size(pos2(right - width, top), vec2(width, 28.0));
    let mut faded = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(name));
    if !on {
        faded.set_opacity(0.55);
    }
    let clicked = if matches!(look, Look::Ghost | Look::Quiet) {
        let response = faded.interact(place, ui.scope_id().with(("button", name)), Sense::click());
        if response.hovered() && on {
            theme::fill(faded.painter(), place, 8.0, theme::hover());
        }
        let color = if look == Look::Quiet && !response.hovered() { theme::muted() } else { theme::text() };
        sm(color).weight(500.0).at(faded.painter(), place.min + vec2(11.0, 4.0), words);
        crate::keyboard::ring(faded.painter(), &response, 8.0);
        response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(words).clicked()
    } else {
        button(&faded, place, words, name, look == Look::Main).clicked()
    };
    (clicked && on, place.left())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Main,
    Outline,
    Ghost,
    /// The same with gray words.
    Quiet,
}

/// A field in the look of the settings. Nothing in it is shown when it is secret.
pub fn line_field(ui: &mut Ui, place: Rect, id: egui::Id, text: &mut String, usual: &str, secret: bool) -> Response {
    let painter = ui.painter().clone();
    theme::fill(&painter, place, 8.0, theme::popup_field());
    let edit = egui::TextEdit::singleline(text).password(secret).id(id).char_limit(16_384);
    let edit = edit.frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(sm(theme::text()).format().font_id);
    let inner = place.shrink2(vec2(10.0, 4.0));
    let edit = ui.put(inner, edit);
    if text.is_empty() {
        sm(theme::muted()).within(&painter, inner.min, usual, inner.width());
    }
    theme::focus(&painter, place, 8.0, edit.has_focus());
    edit
}

/// A closed list of choices. Gives the one that was chosen now.
pub fn choice_field(ui: &mut Ui, place: Rect, name: &str, shown: &str, all: &[(String, String)]) -> Option<String> {
    let response = ui.interact(place, ui.scope_id().with(("choice", name)), Sense::click());
    crate::key::plain(ui, &response, place, 9.0);
    sm(theme::text()).within(ui.painter(), place.min + vec2(10.0, 4.0), shown, place.width() - 34.0);
    icons::CHEVRON_DOWN.at(ui.painter(), pos2(place.right() - 20.0, place.top() + 7.0), 14.0, theme::muted());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut chosen = None;
    egui::Popup::menu(&response).frame(crate::title_menu::frame()).show(|ui| {
        ui.set_width(place.width().max(196.0));
        ui.spacing_mut().item_spacing.y = 0.0;
        for (id, words) in all {
            let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
            let response = crate::keyboard::line(ui, response);
            crate::keyboard::named(ui, &response, words);
            theme::row(ui.painter(), row, 8.0, words == shown || response.hovered());
            sm(theme::text()).within(ui.painter(), row.min + vec2(8.0, 4.0), words, row.width() - 16.0);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                chosen = Some(id.clone());
                ui.close();
            }
        }
    });
    chosen
}

impl App {
    /// The name of the computer that the server runs on.
    pub fn machine_name(&self) -> &str {
        match () {
            () if self.is_own_machine() && cfg!(all(target_os = "macos", not(test))) => "this Mac",
            () if self.config.machine.is_empty() || (self.is_own_machine() && !cfg!(test)) => "this computer",
            () => &self.config.machine,
        }
    }

    /// Follows the sign-in of the account that the settings show, and of no other one.
    pub fn follow_sign_in(&mut self) {
        let welcomed = self.welcome_account();
        let shown = self.sheet == Some(Sheet::Settings) || welcomed.is_some();
        let wanted = if shown && self.connected {
            let new = self.new_account.as_ref().and_then(|new| new.created.clone());
            let id = welcomed.or(new).or_else(|| self.pages.account.clone());
            id.filter(|id| self.config.provider(id).is_some_and(|it| it["setup"]["canAuthenticate"] == true))
        } else {
            None
        };
        let follows = |id: &String| {
            self.topics.values().any(|asked| matches!(&asked.topic, Topic::SignIn(followed) if followed == id))
        };
        let missing = wanted
            .clone()
            .filter(|id| !follows(id) && self.sign_ins.all.get(id).is_none_or(|sign_in| sign_in.refused.is_none()));
        if self.topics.values().any(|asked| matches!(&asked.topic, Topic::SignIn(id) if Some(id) != wanted.as_ref())) {
            self.stop_topics(|topic| matches!(topic, Topic::SignIn(id) if Some(id) != wanted.as_ref()));
        }
        // What was typed for another account, or before the settings closed, goes.
        if !shown {
            self.sign_ins = SignIns::default();
        } else {
            self.sign_ins.all.retain(|id, sign_in| Some(id) == wanted.as_ref() || sign_in.pending);
        }
        if let Some(id) = missing {
            self.ask("provider.auth.subscribe", json!({ "instanceId": id }), Topic::SignIn(id));
        }
    }

    pub fn hear_sign_in(&mut self, id: &str, values: Vec<Value>) {
        if let Some(state) = values.into_iter().last() {
            self.sign_ins.all.entry(id.to_owned()).or_default().state = Some(state);
        }
    }

    pub fn sign_in_ended(&mut self, id: String, outcome: Result<Value, String>) {
        // Without a connection it is asked again with the next one.
        if self.connected {
            let why = outcome.err().unwrap_or_else(|| "The sign-in cannot be shown.".into());
            self.sign_ins.all.entry(id).or_default().refused = Some(why);
        }
    }

    /// The answer to a button. `took` says that it carried what was typed.
    pub fn hear_sign_in_asked(&mut self, id: &str, took: bool, outcome: Result<Value, String>) {
        let Some(sign_in) = self.sign_ins.all.get_mut(id) else { return };
        sign_in.pending = false;
        match outcome {
            Ok(_) if took => sign_in.typed.clear(),
            Ok(_) => {}
            Err(problem) => (sign_in.problem, sign_in.opens) = (Some(problem), false),
        }
    }

    fn ask_sign_in(&mut self, id: &str, what: &'static str, mut payload: Value) {
        let sign_in = self.sign_ins.all.entry(id.to_owned()).or_default();
        if std::mem::replace(&mut sign_in.pending, true) {
            return;
        }
        sign_in.problem = None;
        payload["instanceId"] = id.into();
        let took = matches!(what, "provider.auth.respond" | "provider.auth.complete");
        self.ask(what, payload, Topic::SignInAsked { id: id.to_owned(), took });
    }

    /// The account of the message box, when this app can sign in to it. Otherwise it says why not.
    fn account_to_sign_in(&mut self) -> Option<String> {
        let id = self.chosen_model().instance_id;
        let can = self.config.provider(&id).map(|it| it["setup"]["canAuthenticate"] == true);
        match can {
            Some(true) => return Some(id),
            Some(false) => {
                let name = self.config.account_name(&id);
                self.say(format!("{name} signs in with its own program, in a terminal."));
            }
            None => self.open_sheet(Sheet::Settings),
        }
        None
    }

    /// Begins to sign in to the account that the settings show, as soon as its state is known.
    pub fn sign_in_soon(&mut self, id: &str) {
        self.sign_ins.wanted = Some(id.to_owned());
    }

    /// Shows the account of the message box, and begins to sign in when nobody is. Somebody who is signed in chooses
    /// there, because changing the account ends what its agents do now.
    pub fn log_in(&mut self) {
        let Some(id) = self.account_to_sign_in() else { return };
        self.pages.account = Some(id.clone());
        self.open_sheet(Sheet::Settings);
        self.sign_in_soon(&id);
    }

    pub fn log_out(&mut self) {
        let Some(id) = self.account_to_sign_in() else { return };
        let title = format!("{} on {}", self.config.account_name(&id), self.machine_name());
        self.question = Some(Question::SignOut { id, title });
    }

    /// Starts to sign in. The page opens by itself.
    pub fn begin_sign_in(&mut self, id: &str, payload: Value) {
        self.sign_ins.all.entry(id.to_owned()).or_default().opens = true;
        self.ask_sign_in(id, "provider.auth.start", payload);
    }

    /// Whether an agent works now that a change of this account would stop. Those of one maker can share a sign-in.
    fn has_work_of(&self, provider: &Value) -> bool {
        let same = |id: &str| self.config.provider(id).is_some_and(|other| other["driver"] == provider["driver"]);
        let threads = self.shell.threads.values().filter(|thread| thread.deleted_at.is_none() && thread.is_running());
        threads.into_iter().any(|thread| same(&thread.model_selection.instance_id))
    }

    pub fn sign_out(&mut self, id: &str) {
        self.ask_sign_in(id, "provider.auth.logout", json!({}));
    }

    /// The account with its buttons, and what a sign-in asks for. Gives where it ends.
    pub fn sign_in_section(&mut self, ui: &mut Ui, area: Rect, y: f32, id: &str, provider: &Value) -> f32 {
        let painter = ui.painter().clone();
        let (left, right) = (area.left(), area.right());
        let machine = self.machine_name().to_owned();
        let name = self.config.account_name(id);
        let sign_in = self.sign_ins.all.entry(id.to_owned()).or_default();
        let known = sign_in.state.is_some();
        let state = sign_in.state.clone().unwrap_or_default();
        let refused = sign_in.refused.clone();
        let problem = refused.clone().or_else(|| sign_in.problem.clone());
        let method = sign_in.method.clone();
        let ready = !sign_in.pending && refused.is_none();
        let flow = part(&state, "flowId").to_owned();
        let asked = state["interaction"].clone();
        let question = format!("{flow}:{}", part(&asked, "id"));
        if sign_in.typed_for != question {
            sign_in.typed.clear();
            sign_in.typed_for = question;
        }

        let active = is_active(&state);
        let signed_in = is_signed_in(provider, &state);
        let mail = provider["auth"]["email"].as_str().map(str::trim).filter(|mail| !mail.is_empty());
        let mail = mail.filter(|_| signed_in && !active);
        let failed = (state["phase"] == "failed").then(|| state["message"].as_str()).flatten();
        sm(theme::text()).weight(500.0).label(ui, pos2(left, y + 12.0), "Account");

        // The buttons, from the right. With little room they stand below the words.
        let below = right - left < 480.0;
        let about = match mail {
            Some(mail) => format!("Signed in as {mail}"),
            None => description(&state, signed_in, &machine),
        };
        let high = |look: theme::Type, words: &str| look.wrap(&painter, words, right - left).size().y;
        let top = if below {
            let more = failed.map_or(0.0, |failed| 4.0 + high(xs(theme::muted()).size(12.0, 16.0), failed));
            y + 44.0 + high(xs(theme::muted()).size(12.0, 18.0), &about) + more
        } else {
            y + 23.0 + if mail.is_some() { 9.0 } else { 0.0 }
        };
        let mut end = right;
        let mut act: Option<(&'static str, Value)> = None;
        let methods = state["methods"].as_array().cloned().unwrap_or_default();
        if active {
            if !flow.is_empty() {
                let (clicked, next) = wide_button(ui, end, top, "Cancel", "cancel the sign-in", Look::Quiet, ready);
                end = next - 6.0;
                if clicked {
                    act = Some(("provider.auth.cancel", json!({ "flowId": flow })));
                }
            }
            if let Some(page) = page_of(&state).map(str::to_owned) {
                let copy = Rect::from_min_size(pos2(end - 28.0, top), vec2(28.0, 28.0));
                let copied = crate::bar::icon_button(ui, copy, "Copy sign-in link", icons::COPY, 16.0, theme::muted());
                let copied = copied.clicked() && ready;
                end = copy.left() - 6.0;
                let (opened, next) = wide_button(ui, end, top, "Open browser", "open the page", Look::Outline, ready);
                end = next - 6.0;
                if copied || opened {
                    if asked["requiresConsent"] == true {
                        let answer = json!({ "type": "browser", "action": "accept" });
                        let answer = json!({ "flowId": flow, "interactionId": asked["id"], "response": answer });
                        act = Some(("provider.auth.respond", answer));
                    }
                    if opened {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(page));
                    } else {
                        ui.copy_text(page);
                    }
                }
            }
        } else {
            let can = ready && known && provider["enabled"] == true && provider["installed"] == true;
            if signed_in && provider["auth"]["canLogout"] != false {
                let (clicked, next) = wide_button(ui, end, top, "Sign out", "sign out", Look::Ghost, ready && known);
                end = next - 6.0;
                if clicked {
                    self.question =
                        Some(Question::SignOut { id: id.to_owned(), title: format!("{name} on {machine}") });
                }
            }
            let words = match part(&state, "phase") {
                _ if signed_in => "Change account",
                "failed" | "cancelled" => "Retry sign-in",
                _ => "Sign in",
            };
            let (clicked, next) = wide_button(ui, end, top, words, "sign in", Look::Outline, can);
            end = next - 6.0;
            let settled = known && (can || signed_in);
            let wanted = settled && self.sign_ins.wanted.take_if(|wanted| wanted == id).is_some();
            if clicked || (wanted && can && !signed_in) {
                let here = if self.is_own_machine() { "server" } else { "client" };
                let mut payload = json!({ "callbackMode": here });
                if methods.iter().any(|one| one["id"] == method.as_str()) {
                    payload["methodId"] = method.as_str().into();
                }
                if signed_in && self.has_work_of(provider) {
                    self.question = Some(Question::ChangeAccount { id: id.to_owned(), title: name.clone(), payload });
                } else {
                    self.begin_sign_in(id, payload);
                }
            }
            if methods.len() > 1 {
                let mut all = vec![(String::new(), "Provider default".to_owned())];
                all.extend(methods.iter().map(|one| (part(one, "id").to_owned(), part(one, "name").to_owned())));
                let shown = all.iter().find(|(id, _)| *id == method).unwrap_or(&all[0]).1.clone();
                let place = {
                    let wide = (end - left).clamp(60.0, 176.0);
                    Rect::from_min_size(pos2(end - wide, top), vec2(wide, 28.0))
                };
                if let Some(chosen) = choice_field(ui, place, "Sign-in method", &shown, &all)
                    && let Some(sign_in) = self.sign_ins.all.get_mut(id)
                {
                    sign_in.method = chosen;
                }
                end = place.left() - 6.0;
            }
        }

        if asked["type"] == "browser"
            && asked["requiresConsent"] != true
            && asked["opensItself"] != true
            && let Some(page) = page_of(&state)
            && let Some(sign_in) = self.sign_ins.all.get_mut(id)
            && std::mem::take(&mut sign_in.opens)
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(page));
        }

        // The words, in what the buttons leave.
        let room = if below { right - left } else { (end - left - 10.0).max(110.0) };
        let mut bottom = y + 36.0;
        let words = xs(theme::muted()).size(12.0, 18.0).wrap(&painter, &about, room);
        theme::label(ui, pos2(left, bottom), words.clone(), theme::muted());
        bottom += words.size().y;
        if let Some(failed) = failed {
            let words = xs(theme::muted()).size(12.0, 16.0).wrap(&painter, failed, room);
            theme::label(ui, pos2(left, bottom + 4.0), words.clone(), theme::muted());
            bottom += 4.0 + words.size().y;
        }
        bottom = bottom.max(top + 28.0);

        let field = field_id(ui, &format!("sign-in {id}"));
        if asked["type"] == "deviceCode" {
            let wide = sm(theme::muted()).label(ui, pos2(left, bottom + 8.0), "Enter code ").rect.width();
            let code = part(&asked, "userCode");
            let look = sm(theme::text()).mono();
            let words = look.lay(&painter, code, 240.0);
            let place = Rect::from_min_size(pos2(left + wide, bottom + 8.0), words.size());
            let response = theme::label(ui, place.min, words, theme::text());
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).hint("Copy").clicked() {
                ui.copy_text(code.to_owned());
            }
            sm(theme::muted()).label(ui, pos2(place.right(), bottom + 8.0), " in your browser.");
            bottom += 36.0;
        }
        if asked["type"] == "terminal" {
            // Its terminal is open already, unless this computer has none that the app knows.
            if asked["opened"] != true {
                sm(theme::text()).label(ui, pos2(left, bottom + 9.0), "Run this in a terminal");
                let place = Rect::from_min_max(pos2(left, bottom + 35.0), pos2(right, bottom + 63.0));
                theme::fill(&painter, place, 8.0, theme::popup_field());
                let command = part(&asked, "command");
                let look = sm(theme::text()).mono().size(12.0, 18.0);
                look.fit(ui, place.min + vec2(10.0, 5.0), command, place.width() - 46.0);
                let copy = Rect::from_min_size(pos2(place.right() - 28.0, place.top()), vec2(28.0, 28.0));
                if crate::bar::icon_button(ui, copy, "Copy", icons::COPY, 14.0, theme::muted()).clicked() {
                    ui.copy_text(command.to_owned());
                }
                bottom += 63.0;
            }
            let words = "I'm signed in";
            let width = sm(theme::text()).weight(500.0).lay(&painter, words, 200.0).size().x + 22.0;
            if wide_button(ui, left + width, bottom + 10.0, words, "signed in there", Look::Outline, ready).0 {
                let answer = json!({ "type": "terminal" });
                let answer = json!({ "flowId": flow, "interactionId": asked["id"], "response": answer });
                act = Some(("provider.auth.respond", answer));
            }
            bottom += 38.0;
        }
        let key = &asked["fields"][0];
        let asks_key = asked["type"] == "credentials" && key.is_object();
        if asks_key || takes_code(&state) {
            let gives_code = provider["driver"] == "claudeAgent" || asked["callbackKind"] == "code";
            let title = match (asks_key, gives_code) {
                (true, _) => part(key, "label"),
                (false, true) => "Paste the code",
                (false, false) => "If the final localhost page does not load, paste its full URL here.",
            };
            sm(theme::text()).label(ui, pos2(left, bottom + 9.0), title);
            let place = Rect::from_min_max(pos2(left, bottom + 33.0), pos2(right, bottom + 61.0));
            let secret = if asks_key { key["secret"] != false } else { gives_code };
            let mut typed = std::mem::take(&mut self.sign_ins.all.entry(id.to_owned()).or_default().typed);
            let edit = line_field(ui, place, field, &mut typed, "", secret);
            let enter = edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let words = if asks_key { "Connect" } else { "Continue" };
            let on = ready && (asks_key || !typed.trim().is_empty());
            let width = sm(theme::text()).weight(500.0).lay(&painter, words, 200.0).size().x + 22.0;
            let (clicked, _) =
                wide_button(ui, left + width, bottom + 69.0, words, "send what was typed", Look::Outline, on);
            if (clicked || enter) && on {
                act = Some(if asks_key {
                    let values = json!({ part(key, "name"): typed });
                    let answer = json!({ "type": "credentials", "values": values });
                    let answer = json!({ "flowId": flow, "interactionId": asked["id"], "response": answer });
                    ("provider.auth.respond", answer)
                } else {
                    ("provider.auth.complete", json!({ "flowId": flow, "callbackUrl": typed }))
                });
            }
            self.sign_ins.all.entry(id.to_owned()).or_default().typed = typed;
            bottom += 97.0;
        } else {
            // What could be brought back with Ctrl+Z goes with the field.
            ui.ctx().data_mut(|data| data.remove::<egui::widgets::text_edit::TextEditState>(field));
        }
        if let Some(problem) = problem {
            let words = xs(theme::error_text()).size(12.0, 18.0).wrap(&painter, &problem, right - left);
            theme::label(ui, pos2(left, bottom + 8.0), words.clone(), theme::error_text());
            bottom += 8.0 + words.size().y;
        }
        if let Some((what, payload)) = act {
            self.ask_sign_in(id, what, payload);
        }
        bottom + 12.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::fake;
    use eframe::egui::RawInput;

    fn draw(app: &mut App) {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0)));
        let mut output = ctx.run_ui(RawInput { screen_rect, ..RawInput::default() }, |ui| {
            theme::install(ui.ctx());
            app.window(ui);
        });
        output.textures_delta.clear();
    }

    fn window() -> (App, fake::Wire) {
        let (mut app, wire) = fake::window();
        app.config.providers = vec![json!({
            "instanceId": "codex", "driver": "codex", "enabled": true, "installed": true, "status": "ready",
            "auth": { "status": "unknown" }, "setup": { "canAuthenticate": true },
        })];
        app.open_sheet(Sheet::Settings);
        (0..2).for_each(|_| draw(&mut app));
        (app, wire)
    }

    fn drawn(app: &mut App) -> Vec<String> {
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0)));
        let mut output = ctx.run_ui(RawInput { screen_rect, ..RawInput::default() }, |ui| app.window(ui));
        output.textures_delta.clear();
        let opened = output.platform_output.commands.into_iter().filter_map(|command| match command {
            egui::OutputCommand::OpenUrl(link) => Some(link.url),
            _ => None,
        });
        opened.collect()
    }

    #[test]
    fn login_begins_at_once_and_opens_the_page_once() {
        let (mut app, mut wire) = window();
        app.sheet = None;
        draw(&mut app);
        let model = app.config.providers[0]["instanceId"].as_str().unwrap().to_owned();
        app.pages.account = Some(model.clone());
        app.open_sheet(Sheet::Settings);
        app.sign_in_soon(&model);
        draw(&mut app);
        let stream = wire.asked("provider.auth.subscribe").0;
        let idle = json!({ "phase": "idle", "flowId": null, "methods": [], "interaction": null });
        app.take_event(crate::client::Event::Values(stream, vec![idle]));
        draw(&mut app);
        let (id, _) = wire.asked("provider.auth.start");
        app.finish(id, Ok(Value::Null));
        assert!(drawn(&mut app).is_empty());
        let page = json!({ "phase": "waiting", "flowId": "one", "methods": [], "interaction": {
            "type": "browser", "id": "browser", "url": "https://example.com/in", "acceptsCallback": false } });
        app.take_event(crate::client::Event::Values(stream, vec![page]));
        assert_eq!(drawn(&mut app), ["https://example.com/in"]);
        assert!(drawn(&mut app).is_empty(), "only once");
    }

    /// Draws with these events and gives the middle of the words, when they stand somewhere.
    fn place_of(app: &mut App, at: f64, words: &str, events: Vec<egui::Event>) -> Option<egui::Pos2> {
        fn search(shape: &egui::Shape, words: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(all) => all.iter().find_map(|one| search(one, words)),
                egui::Shape::Text(text) if text.galley.text() == words => Some(text.visual_bounding_rect().center()),
                _ => None,
            }
        }
        let ctx = app.ctx.clone();
        let screen_rect = Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1400.0, 900.0)));
        let input = RawInput { screen_rect, events, time: Some(at), ..RawInput::default() };
        let mut output = ctx.run_ui(input, |ui| app.window(ui));
        output.textures_delta.clear();
        output.shapes.iter().find_map(|shape| search(&shape.shape, words))
    }

    #[test]
    fn sign_out_asks_each_time() {
        let (mut app, mut wire) = window();
        app.config.providers[0]["auth"] = json!({ "status": "authenticated", "email": "me@example.com" });
        let stream = wire.asked("provider.auth.subscribe").0;
        let idle = json!({ "phase": "idle", "flowId": null, "methods": [], "interaction": null });
        app.take_event(crate::client::Event::Values(stream, vec![idle]));
        let mut now = 10.0;
        for turn in 0..3 {
            let mut click = |app: &mut App, words: &str| {
                let mut at = None;
                for _ in 0..4 {
                    now += 0.3;
                    at = place_of(app, now, words, Vec::new());
                }
                let pos = at.unwrap_or_else(|| panic!("no {words} in turn {turn}"));
                let button = egui::PointerButton::Primary;
                let press =
                    |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
                now += 0.05;
                // As with a tap: both in one picture.
                place_of(app, now, words, vec![egui::Event::PointerMoved(pos), press(true), press(false)]);
            };
            // This brings the settings to the front.
            click(&mut app, "Setup");
            click(&mut app, "Sign out");
            assert!(app.question.is_some(), "turn {turn}");
            click(&mut app, if turn == 0 { "Cancel" } else { "Confirm" });
            assert!(app.question.is_none(), "turn {turn}");
            if turn > 0 {
                let (id, _) = wire.asked("provider.auth.logout");
                app.finish(id, Ok(json!({})));
            }
        }
    }

    fn waits_for_a_key(flow: &str) -> Value {
        let key = json!({ "name": "apiKey", "label": "OpenAI API key", "secret": true });
        json!({ "phase": "waiting", "flowId": flow, "methods": [],
            "interaction": { "type": "credentials", "id": "apiKey", "fields": [key] } })
    }

    #[test]
    fn a_key_is_kept_until_it_is_taken_and_never_written_down() {
        let (mut app, mut wire) = window();
        let (stream, asked) = wire.asked("provider.auth.subscribe");
        assert_eq!(asked["instanceId"], "codex");
        app.take_event(crate::client::Event::Values(stream, vec![waits_for_a_key("one")]));
        draw(&mut app);
        app.sign_ins.all.get_mut("codex").unwrap().typed = "sk-secret".into();
        draw(&mut app);
        let answer = |key: &str| json!({ "flowId": "one", "response": { "values": { "apiKey": key } } });
        app.ask_sign_in("codex", "provider.auth.respond", answer("sk-secret"));
        app.ask_sign_in("codex", "provider.auth.respond", answer("sk-secret"));
        let (id, payload) = wire.asked("provider.auth.respond");
        assert_eq!(payload["response"]["values"]["apiKey"], "sk-secret");
        app.finish(id, Err("No.".into()));
        draw(&mut app);
        let known = &app.sign_ins.all["codex"];
        assert_eq!((known.typed.as_str(), known.problem.as_deref()), ("sk-secret", Some("No.")));
        assert!(!serde_json::to_string(&app.stored).unwrap().contains("sk-secret"));
        app.ask_sign_in("codex", "provider.auth.respond", answer("sk-secret"));
        let (id, _) = wire.asked("provider.auth.respond");
        app.finish(id, Ok(json!({})));
        assert_eq!(app.sign_ins.all["codex"].typed, "");
        // The next try begins with an empty field.
        app.sign_ins.all.get_mut("codex").unwrap().typed = "old".into();
        app.take_event(crate::client::Event::Values(stream, vec![waits_for_a_key("two")]));
        draw(&mut app);
        assert_eq!(app.sign_ins.all["codex"].typed, "");
        // Without the settings nothing is followed, and nothing of it is kept.
        app.sign_ins.all.get_mut("codex").unwrap().typed = "left".into();
        app.sheet = None;
        draw(&mut app);
        assert!(app.sign_ins.all.is_empty());
        assert!(!app.topics.values().any(|asked| matches!(asked.topic, Topic::SignIn(_))));
    }

    #[test]
    fn only_pages_of_the_web_are_opened() {
        let state = |page: &str| json!({ "phase": "waiting", "interaction": { "type": "browser", "url": page, "acceptsCallback": true } });
        assert!(takes_code(&state("https://claude.ai/oauth")));
        for page in ["file:///etc/passwd", "ms-settings:", "javascript:alert(1)", "C:\\a.exe", ""] {
            assert_eq!(page_of(&state(page)), None, "{page}");
            assert!(!takes_code(&state(page)));
        }
    }

    #[test]
    fn says_what_a_sign_in_waits_for() {
        let of = |state: Value, signed_in| description(&state, signed_in, "laptop");
        assert_eq!(of(json!({ "phase": "idle" }), false), "Sign in on laptop.");
        assert_eq!(of(json!({ "phase": "starting", "message": "Starting sign-in." }), true), "Starting sign-in.");
        let browser = json!({ "phase": "waiting", "message": "Complete.", "interaction": { "type": "browser" } });
        assert_eq!(of(browser, false), "Finish signing in in your browser.");
        assert_eq!(of(json!({ "phase": "verifying", "message": "Checking." }), false), "Checking.");
        assert_eq!(of(json!({ "phase": "succeeded" }), true), "Signed in.");
    }

    #[test]
    fn changing_the_account_asks_only_while_its_agents_work() {
        let (mut app, mut wire) = window();
        let provider = app.config.providers[0].clone();
        assert!(!app.has_work_of(&provider));
        let mut thread = crate::model::Thread { id: "t".into(), ..Default::default() };
        thread.model_selection.instance_id = "codex".into();
        app.shell.threads.insert("t".into(), thread.clone());
        assert!(!app.has_work_of(&provider));
        thread.status = "running".into();
        thread.activity_run_status = Some("running".into());
        app.shell.threads.insert("t".into(), thread);
        assert!(app.has_work_of(&provider));
        app.question = Some(Question::ChangeAccount {
            id: "codex".into(),
            title: "Codex".into(),
            payload: json!({ "callbackMode": "server" }),
        });
        app.answer_question_of_app(false);
        assert!(!wire.has_asked("provider.auth.start", "server"));
        app.question = Some(Question::ChangeAccount {
            id: "codex".into(),
            title: "Codex".into(),
            payload: json!({ "callbackMode": "server" }),
        });
        app.answer_question_of_app(true);
        assert_eq!(wire.asked("provider.auth.start").1["callbackMode"], "server");
    }
}
