//! What a person should know before work fails: the triangle below the threads when the computer has too much
//! to do or its disk is full, and the note above a conversation when its agent cannot work as it should.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::pages::Sheet;
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, sm, tint, xs};
use chrono::{Days, Local, TimeZone};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const HOUR: i64 = 60 * 60 * 1000;

/// A warning of one kind that the person does not want to see for now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hidden {
    environment: String,
    kind: String,
    /// When the problem began, so that the next one shows again.
    since: Option<i64>,
    /// Until when it stays away. Nothing means until the problem ends.
    until: Option<i64>,
}

#[derive(Clone, Copy)]
enum Hide {
    UntilClear,
    Hour,
    Tomorrow,
}

/// The kinds that are bad enough for a triangle, the one a person can do most about first.
fn severe(pressure: &Value) -> impl Iterator<Item = &'static str> {
    ["memory", "disk", "cpu", "io"].into_iter().filter(move |kind| pressure[*kind] == "severe")
}

fn began(pressure: &Value, kind: &str) -> Option<i64> {
    pressure["severeSince"][kind].as_i64()
}

fn shown(hidden: &[Hidden], environment: &str, pressure: &Value, now: i64) -> Vec<&'static str> {
    let is_hidden = |kind: &str| {
        hidden.iter().any(|one| {
            one.environment == environment
                && one.kind == kind
                && one.until.map_or(one.since == began(pressure, kind), |until| now < until)
        })
    };
    severe(pressure).filter(|kind| !is_hidden(kind)).collect()
}

/// Nine in the morning of the next day.
fn tomorrow(now: i64) -> i64 {
    let day = Local.timestamp_millis_opt(now).earliest().map(|now| now.date_naive() + Days::new(1));
    let nine = day.and_then(|day| Local.from_local_datetime(&day.and_hms_opt(9, 0, 0)?).earliest());
    nine.map_or(now + 24 * HOUR, |nine| nine.timestamp_millis())
}

fn hide(hidden: &mut Vec<Hidden>, environment: &str, pressure: &Value, kinds: &[&str], how: Hide, now: i64) {
    hidden.retain(|one| {
        let again = one.environment == environment && kinds.contains(&one.kind.as_str());
        !again && one.until.is_none_or(|until| now < until)
    });
    hidden.extend(kinds.iter().map(|kind| {
        let since = began(pressure, kind);
        let until = match how {
            Hide::Tomorrow => Some(tomorrow(now)),
            Hide::UntilClear if since.is_some() => None,
            Hide::UntilClear | Hide::Hour => Some(now + HOUR),
        };
        Hidden { environment: environment.to_owned(), kind: (*kind).to_owned(), since, until }
    }));
}

fn title(kind: &str, machine: &str) -> String {
    match kind {
        "memory" => format!("{machine} is low on memory"),
        "disk" => format!("{machine} is almost out of disk space"),
        "io" => format!("Disk I/O waits on {machine}"),
        _ => format!("{machine} is overloaded"),
    }
}

fn explanation(kind: &str, pressure: &Value) -> String {
    match (kind, pressure["diskFreeBytes"].as_f64()) {
        ("memory", _) => "Agents keep waiting while the system frees up memory, so they may stop responding. Stopping the largest agent helps the rest.".into(),
        ("disk", None) => "Agents fail once the disk is full. Remove worktrees you no longer need.".into(),
        ("disk", Some(free)) => format!("{} left where Slop Factory keeps its data and worktrees. Agents fail once it is full. Remove worktrees you no longer need.", bytes(free)),
        ("io", _) => "Some tasks are waiting for disk reads or writes.".into(),
        _ => "Some tasks are waiting for a free CPU.".into(),
    }
}

/// `4.50 GB`, with three digits as in the web app.
fn bytes(value: f64) -> String {
    let mut value = value / 1024.0;
    let mut units = ["KB", "MB", "GB", "TB"].into_iter().peekable();
    loop {
        let unit = units.next().unwrap_or("TB");
        let words = match value {
            ..9.995 => format!("{value:.2}"),
            ..99.95 => format!("{value:.1}"),
            _ => format!("{value:.0}"),
        };
        if words.parse::<f64>().is_ok_and(|words| words < 1024.0) || units.peek().is_none() {
            return format!("{words} {unit}");
        }
        value /= 1024.0;
    }
}

/// How an agent stands, in the words of the web app.
#[derive(Debug, PartialEq)]
struct Note {
    title: String,
    words: String,
    look: Look,
    /// What its button does: opens the settings of the account, or only looks again.
    sets_up: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Plain,
    Warning,
    Error,
}

/// What an old or broken version of an agent is called, and what to do about it.
pub fn advice(provider: &Value) -> Option<(&'static str, String)> {
    let advice = &provider["compatibilityAdvisory"];
    let title = match advice["status"].as_str() {
        Some("graceful") => "Limited support",
        Some("unsupported") => "Unsupported version",
        Some("broken") => "Known broken version",
        _ => return None,
    };
    let better = advice["recommendedVersion"].as_str().map(|version| format!("v{version}"));
    let better = better.or_else(|| advice["recommendedRange"].as_str().map(str::to_owned));
    let words = advice["message"].as_str().map(str::to_owned);
    Some((
        title,
        words.unwrap_or_else(|| {
            better.map_or_else(|| "Update for full support.".into(), |better| format!("Use {better} for full support."))
        }),
    ))
}

/// The note above a conversation with this account, as `ProviderStatusBanner.tsx` has it.
fn note(provider: &Value, name: &str, machine: &str) -> Option<Note> {
    let status = provider["status"].as_str().unwrap_or_default();
    let signed_out = provider["auth"]["status"] == "unauthenticated";
    let installed = provider["installed"] == true;
    let advised = provider["compatibilityAdvisory"]["status"].as_str().unwrap_or_default();
    let is_known_out = status == "error" && signed_out;
    let broken = advised == "broken" && !is_known_out;
    let too_old = status == "ready" && advised == "unsupported";
    let is_checked = installed || status != "warning" || provider["auth"]["status"] != "unknown";
    if status == "disabled" || !is_checked || (status == "ready" && !broken && !too_old) {
        return None;
    }
    let can = |what: &str| provider["setup"][what] == true;
    if (!installed && can("canInstall")) || (installed && signed_out && can("canAuthenticate")) {
        let (title, words) = if installed {
            (format!("{name} is not signed in on {machine}"), "Sign in to use it here.")
        } else {
            (format!("{name} is not set up on {machine}"), "Install it and sign in. It takes about a minute.")
        };
        let sets_up = Some(format!("Set up {name}"));
        return Some(Note { title, words: words.into(), look: Look::Plain, sets_up });
    }
    let version = provider["version"].as_str().unwrap_or_default();
    let own = || provider["message"].as_str().map(str::to_owned);
    let (title, words) = if broken || too_old {
        let what = if broken { "known to be broken" } else { "unsupported" };
        (format!("{name} {version} is {what}"), advice(provider).map(|(_, words)| words))
    } else if is_known_out {
        (format!("{name} is not signed in"), own())
    } else {
        (format!("{name} has a problem"), own())
    };
    let words = words.unwrap_or_else(|| match status {
        _ if signed_out => "Sign in again to use it.".into(),
        "error" => format!("{name} did not start. Check that it is installed, then try again."),
        _ => format!("{name} may not work as usual right now."),
    });
    let look = if !broken && (too_old || status == "warning") { Look::Warning } else { Look::Error };
    Some(Note { title, words, look, sets_up: None })
}

impl App {
    pub fn is_pressed(&self) -> bool {
        !self.severe_kinds().is_empty()
    }

    fn severe_kinds(&self) -> Vec<&'static str> {
        // What was said before the connection ended is old.
        let pressure = self.config.pressure.as_ref().filter(|_| self.connected);
        pressure.map_or_else(Vec::new, |pressure| {
            shown(&self.stored.hidden_warnings, &self.config.environment, pressure, self.now)
        })
    }

    /// The triangle at the end of the row below the threads. Gives whether it is there.
    pub fn pressure_warning(&mut self, ui: &mut Ui, right: f32, top: f32) -> bool {
        let kinds = self.severe_kinds();
        let Some(first) = kinds.first() else { return false };
        let machine = self.machine_name().to_owned();
        let words = title(first, &machine);
        let place = square(right - 28.0, top, 28.0);
        let response = icon_button(ui, place, &words, icons::TRIANGLE_ALERT, 16.0, theme::warning_text());
        icons::TRIANGLE_ALERT.draw(ui.painter(), place.center(), 16.0, theme::warning_text());
        let menu = egui::Popup::menu(&response).align(egui::RectAlign::TOP_END).frame(crate::title_menu::frame());
        let menu = menu.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let mut chosen = None;
        let pressure = self.config.pressure.clone().unwrap_or_default();
        menu.show(|ui| {
            ui.set_width(PANEL);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (place, kind) in kinds.iter().enumerate() {
                let title = sm(theme::text()).weight(600.0).wrap(ui.painter(), &title(kind, &machine), PANEL - 16.0);
                let about =
                    xs(theme::muted()).size(11.0, 16.0).wrap(ui.painter(), &explanation(kind, &pressure), PANEL - 16.0);
                let gap = if place == 0 { 8.0 } else { 12.0 };
                let height = gap + title.size().y + 4.0 + about.size().y;
                let (rect, _) = ui.allocate_exact_size(vec2(PANEL, height), Sense::hover());
                let below = rect.min + vec2(8.0, gap + title.size().y + 4.0);
                theme::label(ui, rect.min + vec2(8.0, gap), title, theme::text());
                theme::label(ui, below, about, theme::muted());
            }
            self.heaviest_agents(ui, &pressure);
            let (rect, _) = ui.allocate_exact_size(vec2(PANEL, 41.0), Sense::hover());
            theme::rule(ui.painter(), rect.left() + 8.0, rect.right() - 8.0, rect.top() + 12.0, theme::border());
            xs(theme::muted()).at(ui.painter(), rect.min + vec2(8.0, 21.0), "Dismiss notice");
            let ends = pressure["severeSince"].is_object();
            let choices: [(Icon, &str, Hide); 3] = [
                (icons::CIRCLE_CHECK, "Until it clears", Hide::UntilClear),
                (icons::CLOCK, "For 1 hour", Hide::Hour),
                (icons::CALENDAR_CLOCK, "Until tomorrow", Hide::Tomorrow),
            ];
            for (icon, words, how) in choices.into_iter().skip(usize::from(!ends)) {
                if crate::bar::menu_item(ui, Some(icon), words).clicked() {
                    chosen = Some(how);
                    ui.close();
                }
            }
        });
        if let Some(how) = chosen {
            let environment = self.config.environment.clone();
            hide(&mut self.stored.hidden_warnings, &environment, &pressure, &kinds, how, self.now);
        }
        true
    }

    /// What needs the most memory or work. Only the TypeScript server says it.
    fn heaviest_agents(&mut self, ui: &mut Ui, pressure: &Value) {
        let by_work = pressure["cpu"] == "severe" && pressure["memory"] != "severe";
        for (place, agent) in pressure["heaviestAgents"].as_array().into_iter().flatten().enumerate() {
            let above = if place == 0 { 8.0 } else { 4.0 };
            let (rect, _) = ui.allocate_exact_size(vec2(PANEL, 16.0 + above), Sense::hover());
            let line = rect.top() + above;
            let kind = agent["agent"].as_str().unwrap_or("Agent");
            let id = agent["threadId"].as_str();
            let known = id.and_then(|id| self.shell.threads.get(id)).map(|thread| thread.title.clone());
            let name = known.unwrap_or_else(|| if id.is_none() { format!("{kind} (shared)") } else { kind.into() });
            let used = match agent["cpuCores"].as_f64().filter(|_| by_work) {
                Some(1.0) => "1 core".into(),
                Some(cores) => format!("{cores} cores"),
                None => bytes(agent["memoryBytes"].as_f64().unwrap_or(0.0)),
            };
            let mut right = rect.right() - 8.0;
            if let Some(id) = id {
                let stop = xs(theme::muted()).lay(ui.painter(), "Force stop", 80.0);
                right -= stop.size().x;
                let place = Rect::from_min_size(pos2(right, line), stop.size());
                let response = ui.interact(place, ui.scope_id().with(("force stop", id)), Sense::click());
                let color = if response.hovered() { theme::text() } else { theme::muted() };
                ui.painter().galley_with_override_text_color(place.min, stop, color);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.ask(
                        "orchestration.forceStopThread",
                        json!({ "threadId": id }),
                        Topic::Action("The thread was not stopped"),
                    );
                }
                right -= 8.0;
            }
            let used = xs(theme::muted()).lay(ui.painter(), &used, 80.0);
            right -= used.size().x;
            theme::label(ui, pos2(right, line), used, theme::muted());
            let room = right - rect.left() - 16.0;
            let wide = xs(theme::text()).fit(ui, pos2(rect.left() + 8.0, line), &name, room).rect.width();
            let place = Rect::from_min_size(pos2(rect.left() + 8.0, line), vec2(wide, 16.0));
            if let Some(id) = id
                && ui.interact(place, ui.scope_id().with(("heavy", id)), Sense::click()).clicked()
            {
                self.go_to_thread(id);
                ui.close();
            }
        }
    }

    /// Says above the conversation that its agent is signed out, too old or not there.
    pub fn agent_note(&mut self, ui: &mut Ui, area: Rect) {
        self.note_height = 0.0;
        let id = self.chosen_model().instance_id;
        let Some(provider) = self.config.provider(&id) else { return };
        let Some(note) = note(provider, &self.config.account_name(&id), self.machine_name()) else { return };
        let key = format!("{id}\0{}\0{}", note.title, note.words);
        if self.seen_notes.contains(&key) {
            return;
        }
        let can_sign_in = provider["setup"]["canAuthenticate"] == true;
        let place = ui.scope_id().with(("note about", &self.open, &key));
        let at_once = self.settles();
        crate::motion::passing(ui, place, (true, at_once), (crate::motion::COLORS, -4.0), |ui, up| {
            self.note_card(ui, area.translate(vec2(0.0, up)), &id, &key, &note, can_sign_in);
        });
    }

    fn note_card(&mut self, ui: &mut Ui, area: Rect, id: &str, key: &str, note: &Note, can_sign_in: bool) {
        let painter = ui.painter().clone();
        let (color, below, sign, edge) = match note.look {
            Look::Plain => (theme::text(), theme::muted(), theme::muted(), theme::popup_line()),
            Look::Warning => (
                theme::warning_text(),
                tint(theme::warning_text(), 0.8),
                theme::warning(),
                tint(theme::warning(), 0.32),
            ),
            Look::Error => (theme::error_text(), theme::error_text(), theme::error(), tint(theme::error(), 0.32)),
        };
        let most = area.width() - 32.0 - 86.0;
        let title = sm(color).weight(500.0).lay(&painter, &note.title, most);
        let action = note.sets_up.as_deref();
        let words_of_action = xs(theme::text()).weight(500.0).lay(&painter, action.unwrap_or("Refresh"), 220.0);
        let button = words_of_action.size().x + if action.is_some() { 16.0 } else { 34.0 };
        let mut job = egui::text::LayoutJob::single_section(note.words.clone(), sm(below).format());
        job.wrap = egui::text::TextWrapping {
            max_width: if action.is_some() { most - button - 12.0 } else { most },
            max_rows: 3,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        let words = painter.layout_job(job);
        let row = words.size().x + if action.is_some() { 12.0 + button } else { 0.0 };
        let wide = row.max(title.size().x).max(if action.is_some() { 0.0 } else { 240.0 });
        let height = words.size().y + if action.is_some() { 54.0 } else { 82.0 };
        let size = vec2(wide + 86.0, height);
        let card = Rect::from_min_size(pos2((area.center().x - size.x / 2.0).round(), area.top() + 12.0), size);
        self.note_height = card.bottom() - area.top();
        // Clicks on the note must not reach what is below it.
        let note_id = ui.scope_id().with("agent note");
        ui.interact(card, note_id, Sense::click());
        theme::float_in(&painter, card, 12.0, theme::popup(), edge);
        icons::INFO.at(&painter, card.min + vec2(15.0, 17.0), 16.0, sign);
        let left = card.left() + 39.0;
        theme::selectable(ui, pos2(left, card.top() + 15.0), title, color, note_id.with("title"));
        let at = pos2(left, card.top() + if action.is_some() { 39.0 } else { 37.0 });
        let after = at.y + words.size().y;
        theme::selectable(ui, at, words.clone(), below, note_id.with("description"));
        let place = if action.is_some() {
            Rect::from_min_size(pos2(at.x + words.size().x + 12.0, at.y - 2.0), vec2(button, 24.0))
        } else {
            Rect::from_min_size(pos2(left + wide - button, after + 8.0), vec2(button, 24.0))
        };
        let response = ui.interact(place, ui.scope_id().with("what to do about the agent"), Sense::click());
        let since = crate::motion::mark(ui);
        let fill = if action.is_some() { theme::primary() } else { theme::popup_control() };
        crate::key::key(ui, &response, place, 8.0, fill);
        if action.is_none() {
            icons::REFRESH_CW.at(&painter, place.min + vec2(6.0, 5.0), 14.0, theme::muted());
        }
        let words = place.right_top() - vec2(8.0 + words_of_action.size().x, -4.0);
        painter.galley(words, words_of_action, theme::text());
        crate::motion::press(ui, &response, since);
        let clicked = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        let mut opens = clicked && action.is_some();
        if clicked && action.is_none() {
            let payload = json!({ "instanceId": id, "refreshModels": true });
            self.ask("server.refreshProviders", payload, Topic::Action("The account was not checked"));
        }
        if action.is_none() && can_sign_in {
            opens |= word_button(ui, place.left() - 12.0, place.center().y, "Open provider setup");
        }
        if opens {
            self.pages.account = Some(id.to_owned());
            self.open_sheet(Sheet::Settings);
        }
        let cross = square(left + wide + 8.0, card.top() + 13.0, 24.0);
        if icon_button(ui, cross, "Dismiss the note about the agent", icons::X, 14.0, theme::muted()).clicked() {
            self.seen_notes.insert(key.to_owned());
        }
    }
}

const PANEL: f32 = 312.0;

/// Words that do something, ending at `right`.
fn word_button(ui: &Ui, right: f32, middle: f32, words: &str) -> bool {
    let text = sm(theme::text()).weight(500.0).lay(ui.painter(), words, 220.0);
    let place = Rect::from_min_size(pos2(right - text.size().x, middle - text.size().y / 2.0), text.size());
    let response = ui.interact(place, ui.scope_id().with(words), Sense::click());
    let color = crate::motion::near(ui, &response, theme::text(), theme::muted());
    ui.painter().galley_with_override_text_color(place.min, text, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The sign in front of the version of an agent that is too old.
pub fn advice_sign(ui: &Ui, center: egui::Pos2, id: &str, provider: &Value) {
    let Some((title, words)) = advice(provider) else { return };
    let place = Rect::from_center_size(center, vec2(20.0, 20.0));
    let response = ui.interact(place, ui.scope_id().with(("advice", id)), Sense::click());
    if response.hovered() {
        theme::fill(ui.painter(), place, 6.0, theme::hover());
    }
    icons::TRIANGLE_ALERT.draw(ui.painter(), center, 14.0, theme::warning());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(title);
    egui::Popup::menu(&response).align(egui::RectAlign::BOTTOM_END).frame(crate::title_menu::frame()).show(|ui| {
        let about = xs(theme::warning_text()).size(12.0, 16.0).wrap(ui.painter(), &words, PANEL - 24.0);
        let (rect, _) = ui.allocate_exact_size(vec2(PANEL, 44.0 + about.size().y), Sense::hover());
        sm(theme::text()).weight(600.0).label(ui, rect.min + vec2(12.0, 10.0), title);
        let id = ui.scope_id().with(("account advice", id));
        theme::selectable(ui, rect.min + vec2(12.0, 30.0), about, theme::warning_text(), id);
    });
}

/// The color of the dot of an account.
pub fn state_color(provider: &Value) -> Color32 {
    match provider["status"].as_str() {
        _ if provider["enabled"] != true => tint(theme::muted(), 0.5),
        Some("ready") => theme::info_text(),
        Some("error") => theme::error(),
        Some("disabled") => tint(theme::muted(), 0.5),
        _ => theme::warning(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_that_was_hidden_comes_back_with_the_next_problem() {
        let full = |since: i64| json!({ "memory": "elevated", "disk": "severe", "cpu": "none", "io": "none", "diskFreeBytes": 3.5e9, "severeSince": { "disk": since } });
        let mut hidden = Vec::new();
        assert_eq!(shown(&hidden, "here", &full(5), 100), ["disk"]);
        hide(&mut hidden, "here", &full(5), &["disk"], Hide::UntilClear, 100);
        assert!(shown(&hidden, "here", &full(5), 100 * HOUR).is_empty());
        assert_eq!(shown(&hidden, "here", &full(6), 100), ["disk"]);
        assert_eq!(shown(&hidden, "there", &full(5), 100), ["disk"]);
        hide(&mut hidden, "here", &full(6), &["disk"], Hide::Hour, 100);
        assert_eq!(hidden.len(), 1);
        assert!(shown(&hidden, "here", &full(7), HOUR).is_empty());
        assert_eq!(shown(&hidden, "here", &full(7), 100 + HOUR), ["disk"]);
        let later = tomorrow(1_800_000_000_000) - 1_800_000_000_000;
        assert!((9 * HOUR..=34 * HOUR).contains(&later));
        assert!(explanation("disk", &full(1)).starts_with("3.26 GB left"));
        assert_eq!((bytes(1024.0 * 1023.99), bytes(5e12)), ("1.00 MB".into(), "4.55 TB".into()));
    }

    #[test]
    fn a_conversation_says_what_is_wrong_with_its_agent() {
        let agent = |status: &str, auth: &str, advice: Value| {
            json!({ "status": status, "installed": true, "version": "1.2.3", "auth": { "status": auth },
                "setup": { "canAuthenticate": true }, "compatibilityAdvisory": advice, "message": "Hm." })
        };
        let of = |provider: &Value| note(provider, "Codex", "laptop");
        assert_eq!(of(&agent("ready", "authenticated", json!({ "status": "supported" }))), None);
        assert_eq!(of(&agent("disabled", "unknown", Value::Null)), None);
        let old =
            of(&agent("ready", "authenticated", json!({ "status": "unsupported", "message": "Use 2." }))).unwrap();
        assert_eq!((old.title.as_str(), old.words.as_str()), ("Codex 1.2.3 is unsupported", "Use 2."));
        assert_eq!(old.look, Look::Warning);
        let out = of(&agent("error", "unauthenticated", json!({ "status": "unsupported" }))).unwrap();
        assert_eq!(out.title, "Codex is not signed in on laptop");
        assert_eq!(out.sets_up.as_deref(), Some("Set up Codex"));
        let gone =
            json!({ "status": "error", "installed": false, "auth": { "status": "unknown" }, "message": "Not found." });
        assert_eq!(of(&gone).unwrap().words, "Not found.");
        let checked = json!({ "status": "warning", "installed": false, "auth": { "status": "unknown" } });
        assert_eq!(of(&checked), None);
    }
}
