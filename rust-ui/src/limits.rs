//! How much of the plans is used: the rings in the bottom bar and the usage page.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::clock;
use crate::motion;
use crate::order::{Drawn, One, Page};
use crate::peek::Keyed;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, tint, xs};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

/// Limits that were read so many milliseconds ago are read again when the person looks at them.
const OLD: i64 = 120_000;
/// The same while they only stand below the list.
const LATER: i64 = 600_000;

#[derive(Debug, PartialEq)]
pub struct Reading {
    kind: String,
    label: String,
    pub used: f32,
    pub left: Option<String>,
}

impl Reading {
    pub fn is(&self, kind: &str) -> bool {
        self.kind == kind
    }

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

#[derive(Debug, PartialEq)]
pub struct Group {
    pub name: Option<String>,
    pub readings: Vec<Reading>,
}

fn readings_from(windows: &[&Value], now: i64) -> Vec<Reading> {
    let kind = |kind: &str| windows.iter().copied().find(|window| window["kind"] == kind);
    // Claude also has weekly limits for one model. This is the general one.
    let weekly = windows.iter().copied().find(|window| window["id"] == "seven_day").or_else(|| kind("weekly"));
    let mut shown: Vec<&Value> = [kind("session"), weekly].into_iter().flatten().collect();
    if shown.is_empty() {
        shown = windows.iter().copied().take(2).collect();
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

/// The session limit, then the weekly one; the first two for agents that have neither.
#[cfg(test)]
pub fn readings(limits: &Value, now: i64) -> Vec<Reading> {
    let windows: Vec<&Value> = limits["windows"].as_array().into_iter().flatten().collect();
    readings_from(&windows, now)
}

/// Limits grouped by model pool when an account reports more than one. Single-pool accounts return one unnamed group.
pub fn groups(limits: &Value, now: i64) -> Vec<Group> {
    let windows: Vec<&Value> = limits["windows"].as_array().into_iter().flatten().collect();
    let mut names: Vec<&str> = Vec::new();
    for window in &windows {
        if let Some(name) = window["group"].as_str().map(str::trim).filter(|name| !name.is_empty())
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    if names.len() > 1 {
        let mut out = Vec::new();
        for name in names {
            let group_windows: Vec<&Value> = windows
                .iter()
                .copied()
                .filter(|window| window["group"].as_str().map(str::trim) == Some(name))
                .collect();
            let readings = readings_from(&group_windows, now);
            if !readings.is_empty() {
                out.push(Group { name: Some(name.to_owned()), readings });
            }
        }
        return out;
    }
    let readings = readings_from(&windows, now);
    if readings.is_empty() { Vec::new() } else { vec![Group { name: None, readings }] }
}

/// The group that stands for the account where there is room for one: Gemini for Antigravity.
pub fn front(groups: &[Group]) -> Option<&Group> {
    let is_gemini = |group: &&Group| group.name.as_deref().is_some_and(|it| it.to_ascii_lowercase().contains("gemini"));
    groups.iter().find(is_gemini).or_else(|| groups.first())
}

/// What the two layers of the ring in the strip show: the long limit outside and the short one inside. An account with
/// several pools shows the fullest of each, and one with a single limit has one ring.
fn layers(groups: &[Group]) -> (Option<f32>, Option<f32>) {
    let readings = || groups.iter().flat_map(|group| &group.readings);
    let most = |short: bool| readings().filter(|it| it.is("session") == short).map(|it| it.used).reduce(f32::max);
    (most(false), most(true))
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
    theme::readable(Color32::from_rgb(part(0), part(1), part(2)), theme::hardest(), theme::FOR_ICONS)
}

/// The same in a popup, which is blue until it is a warning and then an error.
pub fn color_in_popup(used: f32) -> Color32 {
    match used {
        used if used >= 100.0 => theme::meter_error(),
        used if used >= 80.0 => theme::meter_warning(),
        _ => theme::primary(),
    }
}

pub fn ring(painter: &Painter, center: Pos2, used: f32) {
    ring_in(painter, center, used, color(used));
}

pub fn wide_ring(painter: &Painter, center: Pos2, radius: f32, used: f32) {
    arc_in(painter, center, radius, used, color(used));
}

/// A ring of which so many percent have this color.
pub fn ring_in(painter: &Painter, center: Pos2, used: f32, color: Color32) {
    arc_in(painter, center, 7.0, used, color);
}

fn arc_in(painter: &Painter, center: Pos2, radius: f32, used: f32, color: Color32) {
    painter.circle_stroke(center, radius, egui::Stroke::new(2.0, tint(theme::text(), 0.15)));
    if used >= 0.5 {
        let steps = 32;
        let arc: Vec<Pos2> = (0..=steps)
            .map(|step| step as f32 / steps as f32 * used / 100.0 * std::f32::consts::TAU)
            .map(|angle| center + Vec2::angled(angle - std::f32::consts::FRAC_PI_2) * radius)
            .collect();
        painter.line(arc, egui::Stroke::new(2.0, color));
    }
}

impl App {
    /// How much of its limit the account of the message box used, as a ring in the strip at the left: the
    /// week outside, the five hours and their number inside. It opens the usage page.
    pub fn limits_button(&mut self, ui: &Ui, rect: Rect) {
        let painter = ui.painter();
        let mut unseen = painter.clone();
        unseen.set_invisible();
        let (_, about) = self.plan_with_keys(&unseen, 0.0, 0.0, -10_000.0);
        let response = ui.interact(rect, ui.scope_id().with("usage"), Sense::click());
        let near = crate::motion::lit(ui, &response, response.hovered());
        painter.rect_filled(rect, 8.0, tint(theme::hover(), near));
        crate::keyboard::ring(painter, &response, 8.0);
        let provider = self.config.provider(&self.chosen_model().instance_id).map(|it| &it["usageLimits"]);
        let groups = provider.filter(|limits| !limits.is_null()).map(|limits| groups(limits, self.now));
        let (outer, inner) = layers(groups.as_deref().unwrap_or_default());
        match outer.or(inner) {
            Some(only) => {
                wide_ring(painter, rect.center(), 13.0, only);
                if let Some(inner) = inner.filter(|_| outer.is_some()) {
                    wide_ring(painter, rect.center(), 9.5, inner);
                }
                let number = inner.unwrap_or(only);
                let size = if number >= 99.5 { 6.5 } else { 8.0 };
                let words = xs(theme::text()).size(size, 10.0).weight(700.0);
                let words = words.lay(painter, &format!("{number:.0}"), 24.0);
                painter.galley(rect.center() - words.size() / 2.0, words, theme::text());
            }
            None => icons::GAUGE.draw(painter, rect.center(), 18.0, theme::icon()),
        }
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Usage"));
        self.peek.record(response.rect, "usage.open");
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(about);
        if response.clicked() && self.run_command(ui, "usage.open") {
            self.log_command("usage.open", None);
        }
    }

    /// A small bar for each account that tells of its plan, as far as there is room. Gives whether there are any.
    pub fn limit_bars(&mut self, ui: &Ui, area: Rect) -> bool {
        let accounts = self.config.providers.iter().filter_map(|provider| {
            let id = provider["instanceId"].as_str()?;
            let used =
                self.groups_of(id).iter().flat_map(|group| &group.readings).map(|it| it.used).reduce(f32::max)?;
            Some((id.to_owned(), used))
        });
        let accounts: Vec<_> = accounts.take(3).collect();
        if accounts.is_empty() {
            return false;
        }
        let wide = (area.width() - 12.0 * (accounts.len() as f32 - 1.0)) / accounts.len() as f32;
        let painter = ui.painter();
        let response = ui.interact(area, ui.scope_id().with("usage"), Sense::click());
        for (number, (id, used)) in accounts.iter().enumerate() {
            let left = area.left() + number as f32 * (wide + 12.0);
            self.provider_mark(painter, pos2(left + 6.0, area.top() + 8.0), 12.0, id, false);
            let color = if response.hovered() { theme::text() } else { theme::muted() };
            let part = xs(color).size(11.0, 14.0).lay(painter, &format!("{used:.0}%"), 40.0);
            let end = left + wide - part.size().x;
            xs(color).size(11.0, 14.0).within(
                painter,
                pos2(left + 16.0, area.top() + 1.0),
                &self.config.account_name(id),
                end - left - 20.0,
            );
            painter.galley(pos2(end, area.top() + 1.0), part, color);
            let bar = Rect::from_min_size(pos2(left, area.top() + 20.0), vec2(wide, 5.0));
            theme::fill(painter, bar, 2.5, tint(theme::text(), 0.12));
            let full = (wide * (used / 100.0).clamp(0.0, 1.0)).max(5.0);
            theme::fill(painter, bar.with_max_x(left + full), 2.5, self::color(*used));
        }
        crate::keyboard::ring(painter, &response, 6.0);
        crate::keyboard::named(ui, &response, "Usage");
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.keys(self, "Usage", "usage.open").clicked() && self.run_command(ui, "usage.open") {
            self.log_command("usage.open", None);
        }
        true
    }

    /// The bar under the chat: the computer on the left, Usage on the right.
    pub fn old_footer(&mut self, ui: &mut Ui, area: Rect) {
        if area.width() < 8.0 || area.height() < 8.0 {
            return;
        }
        let painter = ui.painter().clone();
        theme::fill(&painter, area, 0.0, theme::surface());
        theme::rule(&painter, area.left(), area.right(), area.top(), theme::border());
        let line = area.top() + 11.5;
        let left = area.left() + 12.0;
        let right = area.right() - 14.0;
        let mut unseen = painter.clone();
        unseen.set_invisible();
        let usage = self.plan_with_keys(&unseen, right, line, left).0;
        let end = (usage - 12.0).max(left);
        let wide = (end - left).max(0.0);
        self.meters(ui, pos2(left, line), [wide, wide], end);
        self.usage_button(ui, right, line, left);
    }

    /// Usage, as one button, from the right end of the bar under the chat.
    fn usage_button(&mut self, ui: &Ui, right: f32, line: f32, most_left: f32) {
        let painter = ui.painter();
        let mut unseen = painter.clone();
        unseen.set_invisible();
        let (start, _) = self.plan_with_keys(&unseen, right, line, most_left);
        let button = Rect::from_min_max(pos2(start - 8.0, line - 5.0), pos2(right + 8.0, line + 21.0));
        let response = ui.interact(button, ui.scope_id().with("usage under the chat"), Sense::click());
        let near = motion::lit(ui, &response, response.hovered());
        theme::fill(painter, button, 8.0, tint(theme::hover(), near));
        let (_, about) = self.plan_with_keys(painter, right, line, most_left);
        crate::keyboard::ring(painter, &response, 8.0);
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Usage"));
        self.peek.record(response.rect, "usage.open");
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).hint(about);
        if response.clicked() && self.run_command(ui, "usage.open") {
            self.log_command("usage.open", None);
        }
    }

    /// The owner knows the shortcut, so it shows only in the tooltip and not beside the rings.
    fn plan_with_keys(&self, painter: &Painter, right: f32, line: f32, most_left: f32) -> (f32, String) {
        let keys = self.shortcuts.label("usage.open");
        let (left, mut about) = self.plan_rings(painter, right, line, most_left);
        if !keys.is_empty() {
            about.push('\n');
            about.push_str(&keys);
        }
        if left - most_left > 60.0
            && self.config.provider(&self.chosen_model().instance_id).is_some_and(|p| !p["usageLimits"].is_null())
        {
            let label = xs(theme::muted()).weight(500.0).lay(painter, "Usage", 58.0);
            let x = left - label.size().x - 8.0;
            painter.galley(pos2(x, line), label, theme::muted());
            (x, about)
        } else {
            (left, about)
        }
    }

    /// Gives where the words begin, and what they say in full.
    fn plan_rings(&self, painter: &Painter, right: f32, line: f32, most_left: f32) -> (f32, String) {
        let instance = self.chosen_model().instance_id;
        let room = |right: f32| (right - most_left).max(0.0);
        let provider = self.config.provider(&instance).filter(|provider| !provider["usageLimits"].is_null());
        let Some(provider) = provider else {
            let text = xs(theme::muted()).weight(500.0).lay(painter, "Usage", room(right));
            let left = right - text.size().x;
            painter.galley(pos2(left, line), text, theme::muted());
            return (left, "Open usage".into());
        };
        let limits = &provider["usageLimits"];
        let name = self.config.account_name(&instance);
        let groups = groups(limits, self.now);
        // The logo says which agent it is, and the email which account. Without one its name does.
        let email = provider["auth"]["email"].as_str().map(str::trim).filter(|email| !email.is_empty());
        let (account, color) = email.map_or((name.as_str(), theme::text()), |email| (email, theme::muted()));
        let mut x = right;
        let mut about = Vec::new();
        if groups.is_empty() {
            let text = xs(theme::muted()).lay(painter, notice(limits), (room(right) - 30.0).max(0.0));
            x -= text.size().x;
            painter.galley(pos2(x, line), text, theme::muted());
            x -= 10.0;
            about.push(notice(limits).to_owned());
        }
        let number = |reading: &Reading| xs(theme::text()).lay(painter, &format!("{:.0}%", reading.used), 60.0);
        let resets_in =
            |reading: &Reading| reading.left.as_ref().map(|left| xs(theme::muted()).lay(painter, left, 80.0));
        // In the bottom bar, show only the primary group (Gemini for Google Antigravity) just like single-pool
        // accounts, with reset times and no extra group prefix. Clicking still opens all groups on the Usage page.
        let bar_readings = front(&groups).map(|group| group.readings.as_slice()).unwrap_or_default();
        // With little room the times go first, and then what is left over. The words of the mouse still say all.
        let has_times = {
            let rings: f32 = bar_readings.iter().map(|reading| number(reading).size().x + 36.0).sum();
            let times: f32 = bar_readings.iter().filter_map(resets_in).map(|words| words.size().x + 6.0).sum();
            rings + times <= room(right)
        };
        for reading in bar_readings.iter().rev() {
            let words = number(reading);
            if room(x) < words.size().x + 22.0 {
                continue;
            }
            if let Some(words) = resets_in(reading).filter(|_| has_times) {
                x -= words.size().x;
                painter.galley(pos2(x, line), words, theme::muted());
                x -= 6.0;
            }
            x -= words.size().x;
            painter.galley(pos2(x, line), words, theme::text());
            x -= 14.0;
            ring(painter, pos2(x, line + 8.0), reading.used);
            x -= 8.0;
            x -= 14.0;
        }
        for group in groups.iter().rev() {
            let mut group_about = Vec::new();
            for reading in group.readings.iter().rev() {
                let resets = reading.left.as_ref().map(|left| format!(", resets in {left}")).unwrap_or_default();
                let prefix = if group.name.is_some() { "  " } else { "" };
                group_about.insert(0, format!("{prefix}{}: {:.0}% used{resets}", reading.label, reading.used));
            }
            if let Some(group_name) = &group.name {
                group_about.insert(0, group_name.clone());
            }
            for entry in group_about.into_iter().rev() {
                about.insert(0, entry);
            }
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
        if self.is_nested() || !self.connected {
            return;
        }
        let shown = focused.then(|| self.chosen_model().instance_id);
        // While they stand below the list they are kept fresh there too.
        let stays = shown == self.limits_seen;
        let in_foot = self.stored.look.stats.iter().any(|it| it == "five" || it == "week");
        if stays && (!in_foot || self.now - self.limits_asked < LATER) {
            return;
        }
        self.limits_seen.clone_from(&shown);
        let Some(id) = shown else { return };
        let checked = self.config.provider(&id).and_then(|provider| provider["usageLimits"]["checkedAt"].as_str());
        if checked.and_then(clock::parse).is_some_and(|at| self.now - at > if stays { LATER } else { OLD }) {
            self.limits_asked = self.now;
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

    pub fn groups_of(&self, id: &str) -> Vec<Group> {
        let provider = self.config.provider(id).filter(|provider| provider["enabled"] != false);
        provider.map(|provider| groups(&provider["usageLimits"], self.now)).unwrap_or_default()
    }

    fn limits_body_height(groups: &[Group]) -> f32 {
        if groups.is_empty() {
            return 84.0;
        }
        if groups.len() == 1 && groups[0].name.is_none() {
            return 146.0;
        }
        let count = groups.len() as f32;
        52.0 + count * 92.0 + (count - 1.0) * 24.0 + 18.0
    }

    pub fn limits_card_height(&self, id: &str) -> f32 {
        let resets = self.resets_height(id);
        let end = if resets > 0.0 { 8.0 } else { 0.0 };
        Self::limits_body_height(&self.groups_of(id)) + resets + end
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
        let groups = self.groups_of(&one.id);
        if let Some(number) = number {
            sm(theme::muted()).at(&painter, pos2(card.left() + 28.0, card.top() + 20.0), &number.to_string());
        }
        // In one line with the icon of the provider, also without a number.
        let left = card.left() + 46.0;
        let end = card.right() - 14.0;
        let end = end - self.order_button(ui, pos2(end, card.top() + 18.0), one, &mut drawn);
        // Give the account email as much room as possible.
        let room = (end - left - 8.0).max(40.0);
        let wide = sm(theme::text()).weight(500.0).fit(ui, pos2(left, card.top() + 20.0), &title, room).rect.width();
        let rest_at = left + wide + 8.0;
        if end - rest_at > 30.0 {
            sm(theme::muted()).fit(ui, pos2(rest_at, card.top() + 20.0), &rest, end - rest_at - 8.0);
        }
        if groups.is_empty() {
            let at = pos2(left, card.top() + 48.0);
            xs(theme::muted()).fit(ui, at, &self.no_limits(&one.id), card.width() - 66.0);
        }
        let half = (card.width() - 80.0) / 2.0;
        let named = groups.len() > 1 || groups.first().is_some_and(|group| group.name.is_some());
        for (group_index, group) in groups.iter().enumerate() {
            let bars_top = if named {
                let heading_top = 52.0 + group_index as f32 * 116.0;
                if group_index > 0 {
                    theme::rule(
                        &painter,
                        card.left() + 20.0,
                        card.right() - 20.0,
                        card.top() + heading_top - 12.0,
                        tint(theme::text(), 0.08),
                    );
                }
                if let Some(group_name) = &group.name {
                    let at = card.min + vec2(20.0, heading_top);
                    xs(theme::muted()).weight(500.0).fit(ui, at, group_name, card.width() - 40.0);
                }
                heading_top + 20.0
            } else {
                56.0
            };
            for (place, reading) in group.readings.iter().enumerate() {
                let at = card.min + vec2(20.0 + place as f32 * (half + 40.0), bars_top);
                let used = sm(theme::muted()).lay(&painter, "used", 60.0);
                let percent = format!("{:.0}%", reading.used);
                let number = sm(theme::text()).size(24.0, 32.0).weight(600.0).lay(&painter, &percent, 90.0);
                let x = at.x + half - used.size().x;
                let room = x - 15.0 - number.size().x - at.x;
                sm(theme::muted()).fit(ui, at + vec2(0.0, 9.0), reading.name(), room);
                theme::label(ui, pos2(x - 5.0 - number.size().x, at.y - 1.0), number, theme::text());
                theme::label(ui, pos2(x, at.y + 9.0), used, theme::muted());
                let track = Rect::from_min_size(at + vec2(0.0, 40.0), vec2(half, 8.0));
                theme::fill(&painter, track, 4.0, tint(theme::text(), 0.1));
                let id = Id::unique(("used", &one.id, group_index, place));
                let part = motion::toward(ui.ctx(), id, reading.used, motion::SLOWER);
                theme::fill(&painter, track.with_max_x(track.left() + half * part / 100.0), 4.0, color_in_popup(part));
                if let Some(left) = &reading.left {
                    xs(theme::muted()).label(ui, at + vec2(0.0, 56.0), &format!("Resets in {left}"));
                }
            }
        }
        let start = card.top() + Self::limits_body_height(&groups) - 8.0;
        let area = Rect::from_min_max(pos2(card.left() + 20.0, start), pos2(card.right() - 20.0, card.bottom()));
        drawn.buttons.extend(self.reset_lines(ui, area, &one.id));
        drawn
    }

    pub fn usage_page(&mut self, ui: &mut Ui, area: Rect) {
        // The settings of the server, with its agents, are not there yet.
        if self.config.providers.is_empty() && self.config.version.is_empty() {
            return crate::light::loading(ui, area, "Loading your limits…");
        }
        let width = (area.width() - 48.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let (mut newest, mut any) = (0, false);
        for provider in &self.config.providers {
            let limits = &provider["usageLimits"];
            let id = provider["instanceId"].as_str().unwrap_or_default();
            any |= self.has_place_in_order(id);
            if provider["enabled"] == false || limits.is_null() {
                continue;
            }
            if !groups(limits, self.now).is_empty() {
                newest = newest.max(limits["checkedAt"].as_str().and_then(clock::parse).unwrap_or(0));
            }
        }
        let mut again = false;
        egui::ScrollArea::vertical().id_salt("usage").auto_shrink(false).show(&mut inside, |ui| {
            let top = ui.max_rect().top();
            let painter = ui.painter().clone();
            let mut y = top + 8.0;
            if newest > 0 {
                let ago = clock::ago(newest, self.now);
                let words = if ago == "now" { "Checked just now".into() } else { format!("Checked {ago} ago") };
                xs(theme::muted()).label(ui, pos2(left, y + 6.0), &words);
            }
            let button = square(left + width - 28.0, y, 28.0);
            again = icon_button(ui, button, "Refresh limits", icons::REFRESH_CW, 14.0, theme::muted()).clicked();
            y += 36.0;
            if any {
                y = self.order_list(ui, Page::Usage, left, width, y);
            } else {
                let words = sm(theme::muted()).lay(&painter, "None of your agents reports a plan limit.", width);
                theme::label(ui, pos2(left + (width - words.size().x) / 2.0, y + 48.0), words, theme::muted());
                y += 116.0;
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
    fn the_ring_in_the_strip_at_the_left_opens_the_usage_page() {
        for x in [26.0, 40.0, 54.0] {
            let mut app = with_accounts();
            let ctx = app.ctx.clone();
            let draw = |app: &mut App, events: Vec<egui::Event>| {
                let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0)));
                let input = egui::RawInput { screen_rect, events, ..Default::default() };
                ctx.run_ui(input, |ui| app.window(ui)).textures_delta.clear();
            };
            let at = pos2(x, 695.0);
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
    fn the_week_is_the_outer_layer_and_the_five_hours_the_inner_one() {
        let of = |windows: Value| layers(&groups(&json!({ "windows": windows }), 0));
        let five = json!({ "kind": "session", "label": "Session", "usedPercent": 30 });
        let week = json!({ "kind": "weekly", "label": "Weekly", "usedPercent": 70 });
        assert_eq!(of(json!([five, week])), (Some(70.0), Some(30.0)));
        assert_eq!(of(json!([week])), (Some(70.0), None));
        assert_eq!(of(json!([five])), (None, Some(30.0)));
        assert_eq!(of(json!([])), (None, None));
        let of_pool = |window: &Value, pool: &str, used: i64| {
            let mut window = window.clone();
            (window["group"], window["usedPercent"]) = (json!(pool), json!(used));
            window
        };
        let pools =
            json!([of_pool(&five, "A", 10), of_pool(&week, "A", 80), of_pool(&five, "B", 60), of_pool(&week, "B", 20)]);
        assert_eq!(of(pools), (Some(80.0), Some(60.0)));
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

    #[test]
    fn groups_multiple_model_pools_and_shows_both_in_the_bar() {
        let limits = json!({ "windows": [
            { "id": "gemini-5h", "kind": "session", "label": "Session", "group": "Gemini Models", "usedPercent": 17.4, "resetsAt": "1970-01-01T04:46:00Z" },
            { "id": "gemini-weekly", "kind": "weekly", "label": "Weekly", "group": "Gemini Models", "usedPercent": 6.2, "resetsAt": "1970-01-07T00:00:00Z" },
            { "id": "3p-5h", "kind": "session", "label": "Session", "group": "Claude and GPT models", "usedPercent": 54.9, "resetsAt": "1970-01-01T04:55:00Z" },
            { "id": "3p-weekly", "kind": "weekly", "label": "Weekly", "group": "Claude and GPT models", "usedPercent": 77.4, "resetsAt": "1970-01-07T00:00:00Z" },
        ]});
        let grouped = groups(&limits, 0);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].name.as_deref(), Some("Gemini Models"));
        assert_eq!(grouped[0].readings.len(), 2);
        assert_eq!(grouped[1].name.as_deref(), Some("Claude and GPT models"));
        assert_eq!(grouped[1].readings.len(), 2);

        let mut app = with_accounts();
        app.now = 0;
        app.config.providers[0]["usageLimits"] = limits;
        assert_eq!(app.limits_card_height("i"), 278.0);
        assert_eq!(
            bar_words(&mut app),
            "First\nGemini Models\n  Session: 17% used, resets in 4h46m\n  Weekly: 6% used, resets in 6d\nClaude and GPT models\n  Session: 55% used, resets in 4h55m\n  Weekly: 77% used, resets in 6d"
        );
    }
}
