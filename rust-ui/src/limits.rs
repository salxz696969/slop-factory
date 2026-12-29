//! How much of the plans is used: the rings in the bottom bar and the usage page.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::motion;
use crate::order::{Drawn, One, Page};
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

/// Limits that were read so many milliseconds ago are read again when the person looks at them.
const OLD: i64 = 120_000;

#[derive(Debug, PartialEq)]
pub struct Reading {
    kind: String,
    label: String,
    pub used: f32,
    pub left: Option<String>,
}

impl Reading {
    fn name(&self) -> &str {
        match self.kind.as_str() {
            "session" => "5-hour limit",
            "weekly" => "Weekly limit",
            "monthly" => "Monthly limit",
            _ => &self.label,
        }
    }

    /// The same where there is little room.
    pub fn short(&self) -> &str {
        match self.kind.as_str() {
            "session" => "5h",
            "weekly" => "Week",
            "monthly" => "Month",
            _ => &self.label,
        }
    }
}

/// `6d`, `4h30m` or `12m`.
pub fn time_left(milliseconds: i64) -> String {
    let minutes = (milliseconds.max(0) + 59_999) / 60_000;
    match (minutes / 1440, minutes / 60, minutes % 60) {
        (0, 0, minutes) => format!("{minutes}m"),
        (0, hours, minutes) => format!("{hours}h{minutes:02}m"),
        (days, ..) => format!("{days}d"),
    }
}

/// The session limit, then the weekly one; the first two for agents that have neither.
pub fn readings(limits: &Value, now: i64) -> Vec<Reading> {
    let windows = limits["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let kind = |kind: &str| windows.iter().find(|window| window["kind"] == kind);
    // Claude also has weekly limits for one model. This is the general one.
    let weekly = windows.iter().find(|window| window["id"] == "seven_day").or_else(|| kind("weekly"));
    let mut shown: Vec<&Value> = [kind("session"), weekly].into_iter().flatten().collect();
    if shown.is_empty() {
        shown = windows.iter().take(2).collect();
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let read = |window: &Value| {
        let resets = window["resetsAt"].as_str().and_then(clock::parse).filter(|at| *at > now);
        Reading {
            kind: text(&window["kind"]),
            label: text(&window["label"]),
            // What is left is rounded, so that both numbers add up.
            used: 100.0 - (100.0 - window["usedPercent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0)).round() as f32,
            left: resets.map(|at| time_left(at - now)),
        }
    };
    shown.into_iter().map(read).collect()
}

/// Why an account shows no limits.
fn notice(limits: &Value) -> &str {
    let given = limits["unavailable"]["message"].as_str();
    match limits["unavailable"]["reason"].as_str() {
        Some("unsupported") => given.unwrap_or("This account has no subscription limits."),
        Some("probeFailed") => given.unwrap_or("Could not read limits."),
        _ => "No limits reported.",
    }
}

/// Green when empty, yellow at half, red when full.
pub fn color(used: f32) -> Color32 {
    const GREEN: [f32; 3] = [0.0, 188.0, 125.0];
    const YELLOW: [f32; 3] = [255.0, 185.0, 0.0];
    const RED: [f32; 3] = [255.0, 100.0, 103.0];
    let (from, to, share) = if used <= 50.0 { (GREEN, YELLOW, used / 50.0) } else { (YELLOW, RED, used / 50.0 - 1.0) };
    let part = |place: usize| (from[place] + (to[place] - from[place]) * share).round() as u8;
    Color32::from_rgb(part(0), part(1), part(2))
}

/// The same in a popup, which is blue until it is a warning and then an error.
pub fn color_in_popup(used: f32) -> Color32 {
    match used {
        used if used >= 100.0 => theme::ERROR_TEXT,
        used if used >= 80.0 => theme::WARNING_TEXT,
        _ => theme::PRIMARY,
    }
}

pub fn ring(painter: &Painter, center: Pos2, used: f32) {
    ring_in(painter, center, used, color(used));
}

/// A ring of which so many percent have this color.
pub fn ring_in(painter: &Painter, center: Pos2, used: f32, color: Color32) {
    painter.circle_stroke(center, 7.0, egui::Stroke::new(2.0, tint(TEXT, 0.15)));
    if used >= 0.5 {
        let steps = 32;
        let arc: Vec<Pos2> = (0..=steps)
            .map(|step| step as f32 / steps as f32 * used / 100.0 * std::f32::consts::TAU)
            .map(|angle| center + Vec2::angled(angle - std::f32::consts::FRAC_PI_2) * 7.0)
            .collect();
        painter.line(arc, egui::Stroke::new(2.0, color));
    }
}

impl App {
    /// The account that is chosen in the message box with its rings, from the right end of the bottom bar to `most_left`. All of it is one
    /// button for the usage page.
    pub fn plan_button(&mut self, ui: &Ui, right: f32, line: f32, most_left: f32) {
        let painter = ui.painter();
        let behind = painter.add(egui::Shape::Noop);
        let (left, about, keys, key_w) = self.plan_with_keys(painter, right, line, most_left);
        let button = Rect::from_min_max(pos2(left - 8.0, line - 5.0), pos2(right + 8.0, line + 21.0));
        let response = ui.interact(button, ui.scope_id().with("usage"), Sense::click());
        let near = crate::motion::lit(ui, &response, response.hovered());
        painter.set(behind, egui::Shape::rect_filled(button, 8.0, tint(theme::HOVER, near)));
        if key_w > 0.0 {
            crate::bar::keys(painter, right, line + 8.0, key_w, &keys, response.hovered());
        }
        crate::keyboard::ring(painter, &response, 8.0);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Usage"));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(about);
        if response.clicked() && self.run_command(ui, "usage.open") {
            self.log_command("usage.open", None);
        }
    }

    /// Where the button begins when it has all the room it wants.
    pub fn plan_left(&self, painter: &Painter, right: f32, line: f32) -> f32 {
        let mut unseen = painter.clone();
        unseen.set_invisible();
        self.plan_with_keys(&unseen, right, line, right - 10_000.0).0 - 8.0
    }

    fn plan_with_keys(&self, painter: &Painter, right: f32, line: f32, most_left: f32) -> (f32, String, String, f32) {
        let keys = self.shortcuts.label("usage.open");
        let w = crate::bar::keys_width(painter, &keys);
        let key_w = if w > 0.0 && right - most_left > 135.0 + w { w } else { 0.0 };
        let gap = if key_w > 0.0 { key_w + 10.0 } else { 0.0 };
        let (left, mut about) = self.plan_rings(painter, right - gap, line, most_left);
        if !keys.is_empty() {
            about.push('\n');
            about.push_str(&keys);
        }
        if left - most_left > 60.0
            && self.config.provider(&self.chosen_model().instance_id).is_some_and(|p| !p["usageLimits"].is_null())
        {
            let label = xs(MUTED).weight(500.0).lay(painter, "Usage", 58.0);
            let x = left - label.size().x - 8.0;
            painter.galley(pos2(x, line), label, MUTED);
            (x, about, keys, key_w)
        } else {
            (left, about, keys, key_w)
        }
    }

    /// Gives where the words begin, and what they say in full.
    fn plan_rings(&self, painter: &Painter, right: f32, line: f32, most_left: f32) -> (f32, String) {
        let instance = self.chosen_model().instance_id;
        let room = |right: f32| (right - most_left).max(0.0);
        let provider = self.config.provider(&instance).filter(|provider| !provider["usageLimits"].is_null());
        let Some(provider) = provider else {
            let text = xs(MUTED).weight(500.0).lay(painter, "Usage", room(right));
            let left = right - text.size().x;
            painter.galley(pos2(left, line), text, MUTED);
            return (left, "Open usage".into());
        };
        let limits = &provider["usageLimits"];
        let name = self.config.account_name(&instance);
        let readings = readings(limits, self.now);
        // The logo says which agent it is, and the email which account. Without one its name does.
        let email = provider["auth"]["email"].as_str().map(str::trim).filter(|email| !email.is_empty());
        let (account, color) = email.map_or((name.as_str(), TEXT), |email| (email, MUTED));
        let mut x = right;
        let mut about = Vec::new();
        if readings.is_empty() {
            let text = xs(MUTED).lay(painter, notice(limits), (room(right) - 30.0).max(0.0));
            x -= text.size().x;
            painter.galley(pos2(x, line), text, MUTED);
            x -= 10.0;
            about.push(notice(limits).to_owned());
        }
        let number = |reading: &Reading| xs(TEXT).lay(painter, &format!("{:.0}%", reading.used), 60.0);
        let resets_in = |reading: &Reading| reading.left.as_ref().map(|left| xs(MUTED).lay(painter, left, 80.0));
        // With little room the times go first, and then what is left over. The words of the mouse still say all.
        let rings: f32 = readings.iter().map(|reading| number(reading).size().x + 36.0).sum();
        let times: f32 = readings.iter().filter_map(resets_in).map(|words| words.size().x + 6.0).sum();
        let has_times = rings + times <= room(right);
        for reading in readings.iter().rev() {
            let resets = reading.left.as_ref().map(|left| format!(", resets in {left}")).unwrap_or_default();
            about.insert(0, format!("{}: {:.0}% used{resets}", reading.label, reading.used));
            let words = number(reading);
            if room(x) < words.size().x + 22.0 {
                continue;
            }
            if let Some(words) = resets_in(reading).filter(|_| has_times) {
                x -= words.size().x;
                painter.galley(pos2(x, line), words, MUTED);
                x -= 6.0;
            }
            x -= words.size().x;
            painter.galley(pos2(x, line), words, TEXT);
            x -= 14.0;
            ring(painter, pos2(x, line + 8.0), reading.used);
            x -= 8.0;
            x -= 14.0;
        }
        about.insert(0, email.map_or_else(|| name.clone(), |email| format!("{name} ({email})")));
        if room(x) < 24.0 {
            return (x + 6.0, about.join("\n"));
        }
        let left = room(x) - 20.0;
        if left > 24.0 {
            let words = xs(color).lay(painter, account, left);
            x -= words.size().x;
            painter.galley(pos2(x, line), words, color);
            x -= 6.0;
        }
        x -= 14.0;
        self.quiet_mark(painter, pos2(x + 7.0, line + 8.0), 14.0, &instance);
        (x, about.join("\n"))
    }

    /// Reads the limits in the bottom bar again when the person comes back to the window or goes to another account,
    /// unless they are fresh. While an agent works, the server asks it by itself.
    pub fn keep_limits(&mut self, focused: bool) {
        if self.is_side || !self.connected {
            return;
        }
        let shown = focused.then(|| self.chosen_model().instance_id);
        if shown == self.limits_seen {
            return;
        }
        self.limits_seen.clone_from(&shown);
        let Some(id) = shown else { return };
        let checked = self.config.provider(&id).and_then(|provider| provider["usageLimits"]["checkedAt"].as_str());
        if checked.and_then(clock::parse).is_some_and(|at| self.now - at > OLD) {
            self.ask("server.refreshProviders", json!({ "limitsOnly": true, "instanceId": id }), Topic::Quiet);
        }
    }

    pub fn read_limits(&mut self, fresh: bool) {
        self.ask("server.refreshProviders", json!({ "limitsOnly": true, "fresh": fresh }), Topic::Quiet);
    }

    /// Why an account shows no numbers.
    pub fn no_limits(&self, id: &str) -> String {
        match self.config.provider(id) {
            None => "Account not found.".to_owned(),
            Some(provider) if provider["enabled"] != true => "This account is switched off.".to_owned(),
            Some(provider) => notice(&provider["usageLimits"]).to_owned(),
        }
    }

    pub fn readings_of(&self, id: &str) -> Vec<Reading> {
        let provider = self.config.provider(id).filter(|provider| provider["enabled"] != false);
        provider.map(|provider| readings(&provider["usageLimits"], self.now)).unwrap_or_default()
    }

    pub fn limits_card_height(&self, id: &str) -> f32 {
        let resets = self.resets_height(id);
        let end = if resets > 0.0 { 8.0 } else { 0.0 };
        (if self.readings_of(id).is_empty() { 84.0 } else { 146.0 }) + resets + end
    }

    /// What the usage page calls an account: its email, and then its own name and its plan. Without an email the name comes first.
    fn title_of(&self, id: &str) -> (String, String) {
        let plan = self.config.provider(id).and_then(|it| it["auth"]["label"].as_str()).unwrap_or_default();
        let plan = plan.trim_end_matches(" Subscription").to_owned();
        let name = self.config.account_name(id);
        match self.email_of(id) {
            Some(email) if email == name => (email, plan),
            Some(email) if plan.is_empty() => (email, name),
            Some(email) => (email, format!("{name} · {plan}")),
            None => (name, plan),
        }
    }

    /// An account on the usage page: its place in the order, how much is used, and its resets.
    pub fn limits_card(&mut self, ui: &mut Ui, card: Rect, one: &One, number: Option<usize>) -> Drawn {
        let mut drawn = Drawn::default();
        let painter = ui.painter().clone();
        let (title, rest) = self.title_of(&one.id);
        let readings = self.readings_of(&one.id);
        if let Some(number) = number {
            sm(MUTED).at(&painter, pos2(card.left() + 28.0, card.top() + 20.0), &number.to_string());
        }
        // In one line with the icon of the provider, also without a number.
        let left = card.left() + 46.0;
        let end = card.right() - 14.0;
        let end = end - self.order_button(ui, pos2(end, card.top() + 18.0), one, &mut drawn);
        // Give the account email as much room as possible.
        let room = (end - left - 8.0).max(40.0);
        let wide = sm(TEXT).weight(500.0).fit(ui, pos2(left, card.top() + 20.0), &title, room).rect.width();
        let rest_at = left + wide + 8.0;
        if end - rest_at > 30.0 {
            sm(MUTED).fit(ui, pos2(rest_at, card.top() + 20.0), &rest, end - rest_at - 8.0);
        }
        if readings.is_empty() {
            let at = pos2(left, card.top() + 48.0);
            xs(MUTED).fit(ui, at, &self.no_limits(&one.id), card.width() - 66.0);
        }
        let half = (card.width() - 80.0) / 2.0;
        for (place, reading) in readings.iter().enumerate() {
            let at = card.min + vec2(20.0 + place as f32 * (half + 40.0), 56.0);
            let used = sm(MUTED).lay(&painter, "used", 60.0);
            let number = sm(TEXT).size(24.0, 32.0).weight(600.0).lay(&painter, &format!("{:.0}%", reading.used), 90.0);
            let x = at.x + half - used.size().x;
            let room = x - 15.0 - number.size().x - at.x;
            sm(MUTED).fit(ui, at + vec2(0.0, 9.0), reading.name(), room);
            theme::label(ui, pos2(x - 5.0 - number.size().x, at.y - 1.0), number, TEXT);
            theme::label(ui, pos2(x, at.y + 9.0), used, MUTED);
            let track = Rect::from_min_size(at + vec2(0.0, 40.0), vec2(half, 8.0));
            theme::fill(&painter, track, 4.0, tint(TEXT, 0.1));
            let id = Id::unique(("used", &one.id, place));
            let part = motion::toward(ui.ctx(), id, reading.used, motion::SLOWER);
            theme::fill(&painter, track.with_max_x(track.left() + half * part / 100.0), 4.0, color_in_popup(part));
            if let Some(left) = &reading.left {
                xs(MUTED).label(ui, at + vec2(0.0, 56.0), &format!("Resets in {left}"));
            }
        }
        let start = card.top() + if readings.is_empty() { 76.0 } else { 138.0 };
        let area = Rect::from_min_max(pos2(card.left() + 20.0, start), pos2(card.right() - 20.0, card.bottom()));
        drawn.buttons.extend(self.reset_lines(ui, area, &one.id));
        drawn
    }

    pub fn usage_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 48.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let mut notices = Vec::new();
        let (mut newest, mut any) = (0, false);
        for provider in &self.config.providers {
            let limits = &provider["usageLimits"];
            let id = provider["instanceId"].as_str().unwrap_or_default();
            any |= self.has_place_in_order(id);
            if provider["enabled"] == false || limits.is_null() {
                continue;
            }
            if !readings(limits, self.now).is_empty() {
                newest = newest.max(limits["checkedAt"].as_str().and_then(clock::parse).unwrap_or(0));
            }
            let silent = limits["unavailable"]["reason"] == "unsupported" && limits["unavailable"]["message"].is_null();
            if !self.has_place_in_order(id) && !silent {
                notices.push(format!("{}: {}", self.title_of(id).0, notice(limits)));
            }
        }
        let mut again = false;
        egui::ScrollArea::vertical().id_salt("usage").auto_shrink(false).show(&mut inside, |ui| {
            let top = ui.max_rect().top();
            let painter = ui.painter().clone();
            let mut y = top + 20.0;
            if newest > 0 {
                let ago = clock::ago(newest, self.now);
                let words = if ago == "now" { "Checked just now".into() } else { format!("Checked {ago} ago") };
                xs(MUTED).label(ui, pos2(left, y + 6.0), &words);
            }
            let button = square(left + width - 28.0, y, 28.0);
            again = icon_button(ui, button, "Refresh limits", icons::REFRESH_CW, 14.0, MUTED).clicked();
            y += 36.0;
            if any {
                let words = xs(MUTED).wrap(&painter, self.about_order(), width);
                let tall = words.size().y;
                theme::label(ui, pos2(left, y), words, MUTED);
                y = self.order_list(ui, Page::Usage, left, width, y + tall + 10.0);
            } else if notices.is_empty() {
                let words = sm(MUTED).lay(&painter, "None of your agents reports a plan limit.", width);
                theme::label(ui, pos2(left + (width - words.size().x) / 2.0, y + 48.0), words, MUTED);
                y += 116.0;
            }
            for notice in &notices {
                xs(MUTED).fit(ui, pos2(left, y), notice, width);
                y += 24.0;
            }
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, y + 48.0)), Sense::hover());
        });
        if again {
            self.read_limits(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window with two accounts, drawn once, and what its bottom bar says.
    fn bar_words(app: &mut App) -> String {
        let ctx = app.ctx.clone();
        let mut about = String::new();
        ctx.run_ui(egui::RawInput::default(), |ui| about = app.plan_rings(ui.painter(), 900.0, 0.0, 0.0).1)
            .textures_delta
            .clear();
        about
    }

    fn with_accounts() -> App {
        let (mut app, _wire) = crate::app::fake::window();
        theme::install(&app.ctx);
        let provider = |id: &str, name: &str, used: u32| {
            json!({ "instanceId": id, "displayName": name, "driver": "codex", "enabled": true, "auth": {},
                "usageLimits": { "windows": [{ "id": "w", "kind": "weekly", "label": "Week", "usedPercent": used }] } })
        };
        app.config.providers = vec![provider("i", "First", 20), provider("j", "Second", 70)];
        app
    }

    #[test]
    fn the_whole_account_at_the_right_opens_the_usage_page() {
        // At its ends and between its parts.
        for x in [1190.0, 1150.0, 1120.0, 1092.0] {
            let mut app = with_accounts();
            let ctx = app.ctx.clone();
            let draw = |app: &mut App, events: Vec<egui::Event>| {
                let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
                let input = egui::RawInput { screen_rect, events, ..Default::default() };
                ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            };
            let at = pos2(x, 783.0);
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(&mut app, vec![egui::Event::PointerMoved(at)]);
            draw(&mut app, vec![press(true)]);
            draw(&mut app, vec![press(false)]);
            assert_eq!(app.sheet, Some(crate::pages::Sheet::Usage), "{x}");
        }
    }

    #[test]
    fn the_bar_shows_the_account_of_the_message_box_at_once() {
        let mut app = with_accounts();
        assert_eq!(bar_words(&mut app), "First\nWeek: 20% used");
        let choice = crate::model::ModelSelection { instance_id: "j".into(), model: "m".into(), options: None };
        app.composer.put_choices("a", Some(choice), None, None);
        assert_eq!(bar_words(&mut app), "Second\nWeek: 70% used");
        // Another thread has its own.
        app.show_thread("b");
        assert_eq!(bar_words(&mut app), "First\nWeek: 20% used");
        // The email tells two accounts apart, also when there is no room for it and without limits.
        app.config.providers[0]["auth"]["email"] = json!("a@example.com");
        assert_eq!(bar_words(&mut app), "First (a@example.com)\nWeek: 20% used");
        app.config.providers[0]["usageLimits"] = json!({ "windows": [] });
        assert_eq!(bar_words(&mut app), "First (a@example.com)\nNo limits reported.");
    }

    #[test]
    fn the_usage_page_calls_an_account_by_its_email() {
        let mut app = with_accounts();
        app.config.providers[0]["auth"] = json!({ "label": "Max Subscription" });
        assert_eq!(app.title_of("i"), ("First".into(), "Max".into()));
        app.config.providers[0]["auth"]["email"] = json!("a@example.com");
        assert_eq!(app.title_of("i"), ("a@example.com".into(), "First · Max".into()));
        app.config.providers[0]["displayName"] = json!("a@example.com");
        assert_eq!(app.title_of("i"), ("a@example.com".into(), "Max".into()));
    }

    #[test]
    fn an_account_without_limits_says_why() {
        assert_eq!(notice(&json!({ "windows": [] })), "No limits reported.");
        assert_eq!(notice(&json!({ "unavailable": { "reason": "probeFailed" } })), "Could not read limits.");
        let given = json!({ "unavailable": { "reason": "unsupported", "message": "Look there." } });
        assert_eq!(notice(&given), "Look there.");
    }

    #[test]
    fn shows_the_session_and_the_general_weekly_limit() {
        let limits = json!({ "windows": [
            { "id": "opus", "kind": "weekly", "label": "Opus", "usedPercent": 5 },
            { "id": "seven_day", "kind": "weekly", "label": "Week", "usedPercent": 61.5, "resetsAt": "1970-01-07T00:00:00Z" },
            { "id": "five_hour", "kind": "session", "label": "5h", "usedPercent": 120, "resetsAt": "1970-01-01T04:30:00Z" },
        ]});
        let shown: Vec<_> =
            readings(&limits, 0).into_iter().map(|one| (one.name().to_owned(), one.used, one.left)).collect();
        let wanted = [
            ("5-hour limit".to_owned(), 100.0, Some("4h30m".to_owned())),
            ("Weekly limit".into(), 61.0, Some("6d".into())),
        ];
        assert_eq!(shown, wanted);
        assert_eq!((color(0.0), color(50.0)), (Color32::from_rgb(0, 188, 125), Color32::from_rgb(255, 185, 0)));
    }
}
