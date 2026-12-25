//! How much of the plans is used: the rings in the bottom bar and the usage page.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::composer::brand;
use crate::theme::{self, MUTED, TEXT, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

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
}

/// `6d`, `4h30m` or `12m`.
fn time_left(milliseconds: i64) -> String {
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

pub fn ring(painter: &Painter, center: Pos2, used: f32) {
    painter.circle_stroke(center, 7.0, egui::Stroke::new(2.0, tint(TEXT, 0.15)));
    if used >= 0.5 {
        let steps = 32;
        let arc: Vec<Pos2> = (0..=steps)
            .map(|step| step as f32 / steps as f32 * used / 100.0 * std::f32::consts::TAU)
            .map(|angle| center + Vec2::angled(angle - std::f32::consts::FRAC_PI_2) * 7.0)
            .collect();
        painter.line(arc, egui::Stroke::new(2.0, color(used)));
    }
}

impl App {
    /// The account that is chosen in the message box with its rings, from the right end of the bottom bar to `most_left`. All of it is one
    /// button for the usage page.
    pub fn plan_button(&mut self, ui: &Ui, right: f32, line: f32, most_left: f32) {
        let painter = ui.painter();
        let behind = painter.add(egui::Shape::Noop);
        let (left, about) = self.plan_rings(painter, right, line, most_left);
        let button = Rect::from_min_max(pos2(left - 8.0, line - 6.0), pos2(right + 8.0, line + 22.0));
        let response = ui.interact(button, ui.scope_id().with("usage"), Sense::click());
        let near = crate::motion::lit(ui, &response, response.hovered());
        painter.set(behind, egui::Shape::rect_filled(button, 8.0, tint(theme::HOVER, near)));
        crate::keyboard::ring(painter, &response, 8.0);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Usage"));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(about);
        if response.clicked() && self.run_command(ui, "usage.open") {
            self.log_command("usage.open", None);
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
        if readings.is_empty() {
            let words = format!("{name}: {}", notice(limits));
            let text = xs(MUTED).lay(painter, &words, room(right));
            let left = right - text.size().x;
            painter.galley(pos2(left, line), text, MUTED);
            return (left, words);
        }
        let mut x = right;
        let mut about = Vec::new();
        for reading in readings.iter().rev() {
            if let Some(left) = &reading.left {
                let words = xs(MUTED).lay(painter, left, 80.0);
                x -= words.size().x;
                painter.galley(pos2(x, line), words, MUTED);
                x -= 6.0;
            }
            let words = xs(TEXT).lay(painter, &format!("{:.0}%", reading.used), 60.0);
            x -= words.size().x;
            painter.galley(pos2(x, line), words, TEXT);
            x -= 14.0;
            ring(painter, pos2(x, line + 8.0), reading.used);
            x -= 8.0;
            let resets = reading.left.as_ref().map(|left| format!(", resets in {left}")).unwrap_or_default();
            about.insert(0, format!("{}: {:.0}% used{resets}", reading.label, reading.used));
            x -= 14.0;
        }
        about.insert(0, name.clone());
        let words = xs(TEXT).lay(painter, &name, room(x));
        let email = provider["auth"]["email"].as_str().map(str::trim).filter(|email| !email.is_empty());
        if let Some(email) = email {
            let left = room(x) - words.size().x - 6.0;
            if left > 24.0 {
                let email = xs(MUTED).lay(painter, email, left);
                x -= email.size().x;
                painter.galley(pos2(x, line), email, MUTED);
                x -= 6.0;
            }
        }
        x -= words.size().x;
        painter.galley(pos2(x, line), words, TEXT);
        (x, about.join("\n"))
    }

    pub fn read_limits(&mut self, fresh: bool) {
        self.ask("server.refreshProviders", json!({ "limitsOnly": true, "fresh": fresh }), Topic::Quiet);
    }

    pub fn usage_page(&mut self, ui: &mut Ui, area: Rect) {
        let width = (area.width() - 48.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let mut accounts = Vec::new();
        let mut notices = Vec::new();
        let mut newest = 0;
        for provider in &self.config.providers {
            let limits = &provider["usageLimits"];
            if provider["enabled"] == false || limits.is_null() {
                continue;
            }
            let name = provider["displayName"].as_str().or(provider["instanceId"].as_str()).unwrap_or_default();
            let readings = readings(limits, self.now);
            if !readings.is_empty() {
                newest = newest.max(limits["checkedAt"].as_str().and_then(clock::parse).unwrap_or(0));
                let plan = provider["auth"]["label"].as_str().unwrap_or_default().trim_end_matches(" Subscription");
                let driver = provider["driver"].as_str().unwrap_or_default();
                accounts.push((name.to_owned(), driver.to_owned(), plan.to_owned(), readings, provider.clone()));
            } else if limits["unavailable"]["reason"] != "unsupported" || limits["unavailable"]["message"].is_string() {
                notices.push(format!("{name}: {}", notice(limits)));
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
                xs(MUTED).at(&painter, pos2(left, y + 6.0), &words);
            }
            let button = square(left + width - 28.0, y, 28.0);
            again = icon_button(ui, button, "Refresh limits", icons::REFRESH_CW, 14.0, MUTED).clicked();
            y += 40.0;
            for (name, driver, plan, readings, provider) in &accounts {
                let more = self.resets_height(provider);
                let high = 146.0 + if more > 0.0 { more + 6.0 } else { 0.0 };
                let card = Rect::from_min_size(pos2(left, y), vec2(width, high));
                theme::fill(&painter, card, 12.0, theme::PANEL);
                let (icon, tone) = brand(driver).unwrap_or((icons::BOT, MUTED));
                icon.brand_or_icon(&painter, card.min + vec2(28.0, 30.0), 16.0, tone);
                let end = sm(TEXT).weight(500.0).within(&painter, card.min + vec2(44.0, 20.0), name, width / 2.0);
                sm(MUTED).within(&painter, card.min + vec2(52.0 + end, 20.0), plan, width / 2.0 - 60.0);
                let half = (width - 80.0) / 2.0;
                for (place, reading) in readings.iter().enumerate() {
                    let at = card.min + vec2(20.0 + place as f32 * (half + 40.0), 56.0);
                    sm(MUTED).within(&painter, at + vec2(0.0, 9.0), reading.name(), half - 120.0);
                    let used = sm(MUTED).lay(&painter, "used", 60.0);
                    let number =
                        sm(TEXT).size(24.0, 32.0).weight(600.0).lay(&painter, &format!("{:.0}%", reading.used), 90.0);
                    let x = at.x + half - used.size().x;
                    painter.galley(pos2(x - 5.0 - number.size().x, at.y - 1.0), number, TEXT);
                    painter.galley(pos2(x, at.y + 9.0), used, MUTED);
                    let track = Rect::from_min_size(at + vec2(0.0, 40.0), vec2(half, 8.0));
                    theme::fill(&painter, track, 4.0, tint(TEXT, 0.1));
                    let share = track.with_max_x(track.left() + half * reading.used / 100.0);
                    theme::fill(&painter, share, 4.0, color(reading.used));
                    if let Some(left) = &reading.left {
                        xs(MUTED).at(&painter, at + vec2(0.0, 56.0), &format!("Resets in {left}"));
                    }
                }
                if more > 0.0 {
                    let place = Rect::from_min_max(card.min + vec2(20.0, 138.0), card.max - vec2(20.0, 8.0));
                    self.resets(ui, place, provider);
                }
                y += high + 12.0;
            }
            if accounts.is_empty() && notices.is_empty() {
                let words = sm(MUTED).lay(&painter, "None of your agents reports a plan limit.", width);
                painter.galley(pos2(left + (width - words.size().x) / 2.0, y + 48.0), words, MUTED);
                y += 116.0;
            }
            for notice in &notices {
                xs(MUTED).within(&painter, pos2(left, y), notice, width);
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
