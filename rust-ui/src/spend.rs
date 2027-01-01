//! What the agents cost and how many tokens they used, on the usage page. The server reads it from the
//! files of the agents, after the person allowed that for each of them.

use crate::app::{App, Topic};
use crate::bar::{icon_button, square};
use crate::composer::{brand, button};
use crate::pages::{segments, switch};
use crate::theme::{self, icons, rgb, sm, tint, xs};
use chrono::{DateTime, Days, Local, NaiveDate, SecondsFormat, TimeDelta, Timelike, Utc};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const PERIODS: [(u16, &str); 4] = [(1, "Past 24h"), (7, "7 days"), (30, "30 days"), (90, "90 days")];
const SHOWN_MODELS: usize = 5;
const PLOT: f32 = 224.0;
/// The highest line of the plot is this far below its upper edge.
const PLOT_TOP: f32 = 8.0 / 260.0 * PLOT;
const LABELS: f32 = 64.0;

/// Name, color and driver of what the server calls a provider here, in the order of the web app.
fn kinds() -> [(&'static str, &'static str, Color32, &'static str); 8] {
    let seen = |hex: u32| theme::seen(rgb(hex));
    [
        ("codex", "Codex", theme::text(), "codex"),
        ("claude", "Claude Code", seen(0xd97757), "claudeAgent"),
        ("grok", "Grok", seen(0xb8b8ba), "grok"),
        ("cursor", "Grok Build", seen(0x8b8b8b), "cursor"),
        ("opencode", "OpenCode", seen(0x5b9bbd), "opencode"),
        ("antigravity", "Google", seen(0x78a9ff), "antigravity"),
        ("pi", "Pi", seen(0x4d9f8a), "pi"),
        ("muse", "Muse Code", seen(0x3f8bff), "muse"),
    ]
}

fn kind(name: &str) -> (&'static str, Color32, &'static str) {
    kinds()
        .into_iter()
        .find(|(known, ..)| *known == name)
        .map_or(("Other", theme::muted(), ""), |it| (it.1, it.2, it.3))
}

#[derive(Default)]
pub struct Spend {
    /// The number of the last question, so that a late answer to another one is left out.
    asked: u64,
    loading: bool,
    summary: Option<Summary>,
    problem: Option<String>,
    all_models: bool,
    /// Agents the person does not want to be read, while the question is open.
    declined: BTreeSet<String>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Amount {
    cost: f64,
    tokens: f64,
}

impl Amount {
    fn of(self, cost: bool) -> f64 {
        if cost { self.cost } else { self.tokens }
    }

    fn add(&mut self, other: Amount) {
        self.cost += other.cost;
        self.tokens += other.tokens;
    }
}

#[derive(Default, Debug)]
struct Model {
    provider: String,
    name: String,
    amount: Amount,
    records: u64,
    unpriced: u64,
}

/// The answer of the server, added up as the page shows it.
#[derive(Default, Debug)]
struct Summary {
    days: u16,
    /// The days or hours of the plot, as the server names them.
    periods: Vec<String>,
    whole: Amount,
    sessions: u64,
    by_provider: BTreeMap<String, Amount>,
    /// By provider and then by period.
    series: BTreeMap<String, BTreeMap<String, Amount>>,
    models: Vec<Model>,
    notes: Vec<String>,
    /// Agents that may not be read yet: account and driver.
    questions: Vec<(String, String)>,
}

fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// The question for a period that ends now, and the names of its parts.
fn period(days: u16, now: DateTime<Local>) -> (Value, Vec<String>) {
    let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
    let day = |date: NaiveDate| date.format("%Y-%m-%d").to_string();
    if days == 1 {
        let until = now.with_second(0).and_then(|it| it.with_nanosecond(0)).unwrap_or(now);
        let since = until - TimeDelta::hours(24);
        // The hours are counted from the beginning of the period, as the server counts them.
        let hours = (0..24).map(|hour| since.to_utc() + TimeDelta::hours(hour));
        let input = json!({
            "sinceDay": day(since.date_naive()), "untilDay": day(until.date_naive()), "timeZone": zone,
            "resolution": "hour", "sinceTime": iso(since.to_utc()), "untilTime": iso(until.to_utc()),
        });
        return (input, hours.map(iso).collect());
    }
    let until = now.date_naive();
    let since = until - Days::new(u64::from(days) - 1);
    let input = json!({ "sinceDay": day(since), "untilDay": day(until), "timeZone": zone, "resolution": "day" });
    (input, since.iter_days().take(usize::from(days)).map(day).collect())
}

fn read(answer: &Value, days: u16, periods: Vec<String>) -> Summary {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let list = |name: &str| answer[name].as_array().cloned().unwrap_or_default();
    let mut sum = Summary { days, periods, ..Summary::default() };
    for bucket in list("buckets") {
        let totals = &bucket["totals"];
        // Thinking is part of the output already.
        let names = ["uncachedInputTokens", "cachedInputTokens", "cacheCreationTokens", "outputTokens"];
        let tokens = names.iter().filter_map(|name| totals[name].as_f64()).sum();
        let amount = Amount { cost: bucket["costUsd"].as_f64().unwrap_or(0.0), tokens };
        let (provider, name) = (text(&bucket["provider"]), text(&bucket["model"]));
        let at = bucket["hourStart"].as_str().and_then(|at| DateTime::parse_from_rfc3339(at).ok());
        let at = if days == 1 { at.map_or_else(String::new, |at| iso(at.to_utc())) } else { text(&bucket["day"]) };
        sum.whole.add(amount);
        sum.by_provider.entry(provider.clone()).or_default().add(amount);
        sum.series.entry(provider.clone()).or_default().entry(at).or_default().add(amount);
        let place = sum.models.iter().position(|it| it.name == name && it.provider == provider);
        let place = place.unwrap_or_else(|| {
            sum.models.push(Model { provider, name, ..Model::default() });
            sum.models.len() - 1
        });
        let model = &mut sum.models[place];
        model.amount.add(amount);
        model.records += bucket["records"].as_u64().unwrap_or(0);
        model.unpriced += bucket["unpricedRecords"].as_u64().unwrap_or(0);
    }
    for source in list("sources") {
        sum.sessions += source["distinctSessions"].as_u64().unwrap_or(0);
        if matches!(source["status"].as_str(), Some("partial" | "failed")) {
            sum.notes.extend(source["message"].as_str().map(str::to_owned));
        }
    }
    sum.questions = list("accessRequests").iter().map(|it| (text(&it["instanceId"]), text(&it["driver"]))).collect();
    sum
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `$1,234.50`.
fn dollars(value: f64) -> String {
    let cents = (value * 100.0).round() as u64;
    format!("${}.{:02}", grouped(cents / 100), cents % 100)
}

/// `950`, `4.33M`, `12.1K` or `120B`.
fn tokens(value: f64) -> String {
    if value.round() < 1e3 {
        return format!("{}", value.round());
    }
    let mut unit = 0;
    while value / 1e3f64.powi(unit + 1) >= 999.5 && unit < 3 {
        unit += 1;
    }
    let short = value / 1e3f64.powi(unit + 1);
    let digits = if short >= 100.0 { 0 } else { 2 - usize::from(short >= 10.0) };
    let words = format!("{short:.digits$}");
    let words = words.split_once('.').filter(|(_, rest)| rest.bytes().all(|it| it == b'0')).map_or(&*words, |it| it.0);
    format!("{words}{}", ["K", "M", "B", "T"][unit as usize])
}

/// The end of the scale and its lines, at round numbers.
fn scale(peak: f64, least: f64) -> (f64, Vec<f64>) {
    if peak <= 0.0 {
        return (0.0, vec![0.0]);
    }
    let raw = peak / 4.0;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = match raw / magnitude {
        it if it > 5.0 => 10.0,
        it if it > 2.0 => 5.0,
        it if it > 1.0 => 2.0,
        _ => 1.0,
    };
    let step = f64::max(step * magnitude, least);
    let count = (peak / step).ceil();
    (count * step, (0..=count as usize).map(|line| line as f64 * step).collect())
}

/// How steep a smooth line is at each point, so that it never goes beyond the points themselves.
fn slopes(points: &[Pos2]) -> Vec<f32> {
    let between: Vec<f32> = points.windows(2).map(|two| (two[1].y - two[0].y) / (two[1].x - two[0].x)).collect();
    let (Some(first), Some(last)) = (between.first(), between.last()) else { return vec![0.0; points.len()] };
    let mut at = vec![*first];
    at.extend(between.windows(2).map(|two| if two[0] * two[1] <= 0.0 { 0.0 } else { (two[0] + two[1]) / 2.0 }));
    at.push(*last);
    for (place, slope) in between.iter().enumerate() {
        if *slope == 0.0 {
            (at[place], at[place + 1]) = (0.0, 0.0);
            continue;
        }
        let (a, b) = (at[place] / slope, at[place + 1] / slope);
        let far = a * a + b * b;
        if far > 9.0 {
            let scale = 3.0 / far.sqrt();
            (at[place], at[place + 1]) = (scale * a * slope, scale * b * slope);
        }
    }
    at
}

fn curve(points: &[Pos2]) -> Vec<Pos2> {
    let slopes = slopes(points);
    let mut line: Vec<Pos2> = points.first().copied().into_iter().collect();
    for (place, two) in points.windows(2).enumerate() {
        let wide = two[1].x - two[0].x;
        let steps = (wide / 3.0).ceil().clamp(2.0, 40.0) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * two[0].y
                + (t3 - 2.0 * t2 + t) * wide * slopes[place]
                + (3.0 * t2 - 2.0 * t3) * two[1].y
                + (t3 - t2) * wide * slopes[place + 1];
            line.push(pos2(two[0].x + wide * t, y));
        }
    }
    line
}

fn below(line: &[Pos2], bottom: f32, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    for point in line {
        mesh.colored_vertex(*point, color);
        mesh.colored_vertex(pos2(point.x, bottom), color);
    }
    for place in 0..(line.len() as u32).saturating_sub(1) * 2 {
        mesh.add_triangle(place, place + 1, place + 2);
    }
    mesh
}

/// `Dec 21`, or `3 PM` for an hour.
fn period_name(name: &str) -> String {
    if let Ok(day) = NaiveDate::parse_from_str(name, "%Y-%m-%d") {
        return day.format("%b %-d").to_string();
    }
    let hour = DateTime::parse_from_rfc3339(name).map(|at| at.with_timezone(&Local));
    hour.map(|at| at.format("%-I %p").to_string()).unwrap_or_default()
}

/// What all agents used since midnight.
#[derive(Default)]
pub struct Today {
    asked: i64,
    amount: Option<Amount>,
}

impl Today {
    pub fn hear(&mut self, answer: &Value) {
        self.amount = Some(read(answer, 0, Vec::new()).whole);
    }

    pub fn words(&self, cost: bool) -> Option<String> {
        self.amount.map(|it| if cost { dollars(it.cost) } else { tokens(it.tokens) })
    }
}

impl Spend {
    /// What was read before may count another account now.
    pub fn forget(&mut self) {
        self.summary = None;
    }
}

impl App {
    /// Asks what was used today every ten minutes, if the person wants to see it below the list.
    pub fn keep_today(&mut self, focused: bool) {
        let wanted = self.stored.look.stats.iter().any(|it| it == "cost" || it == "tokens");
        let looked = focused || self.today.amount.is_none();
        if !wanted || !looked || self.is_nested() || !self.connected || self.now - self.today.asked < 600_000 {
            return;
        }
        self.today.asked = self.now;
        let (mut input, _) = period(2, Local::now());
        input["sinceDay"] = input["untilDay"].clone();
        input["maxStaleMs"] = 300_000.into();
        self.ask("server.getUsageSummary", input, Topic::Today);
    }

    pub fn usage_days(&self) -> u16 {
        PERIODS.iter().map(|(days, _)| *days).find(|days| *days == self.stored.usage_days).unwrap_or(30)
    }

    /// Asks twice, as the web app does: first for what the server knows already, then for all of it.
    pub fn read_spend(&mut self, first: bool, fresh: bool) {
        let days = self.usage_days();
        let (mut input, periods) = period(days, Local::now());
        match (first, fresh) {
            (_, true) => input["awaitRefresh"] = true.into(),
            (true, _) => input["provisional"] = true.into(),
            (false, _) => input["maxStaleMs"] = 60_000.into(),
        }
        let spend = &mut self.pages.spend;
        spend.asked += 1;
        spend.loading = true;
        let topic = Topic::Spend { asked: spend.asked, days, periods, again: first && !fresh };
        self.ask("server.getUsageSummary", input, topic);
    }

    pub fn hear_spend(
        &mut self,
        asked: u64,
        days: u16,
        periods: Vec<String>,
        again: bool,
        outcome: Result<Value, String>,
    ) {
        let spend = &mut self.pages.spend;
        if spend.asked != asked {
            return;
        }
        spend.loading = false;
        match outcome {
            Ok(answer) => {
                spend.problem = None;
                spend.summary = Some(read(&answer, days, periods));
                if again {
                    self.read_spend(false, false);
                }
            }
            Err(problem) => spend.problem = Some(problem),
        }
    }

    pub fn spend_page(&mut self, ui: &mut Ui, area: Rect, cost: bool) {
        if let Some(questions) = self.pages.spend.summary.as_ref().map(|it| it.questions.clone())
            && !questions.is_empty()
        {
            let height = (144.0 + questions.len() as f32 * 63.0 + 24.0).max(area.height());
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
            egui::ScrollArea::vertical().id_salt("agents").auto_shrink(false).show(&mut inside, |ui| {
                let (whole, _) = ui.allocate_exact_size(vec2(area.width(), height), Sense::hover());
                self.usage_question(ui, whole, &questions);
            });
            return;
        }
        let width = (area.width() - 48.0).min(720.0);
        let left = area.center().x - width / 2.0;
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        egui::ScrollArea::vertical().id_salt("spend").auto_shrink(false).show(&mut inside, |ui| {
            let top = ui.max_rect().top();
            let bottom = self.spend(ui, Rect::from_min_size(pos2(left, top + 24.0), vec2(width, 0.0)), cost);
            ui.allocate_rect(Rect::from_min_max(pos2(left, top), pos2(left + width, bottom + 24.0)), Sense::hover());
        });
    }

    /// Draws the page from `place` down, and gives where it ends.
    fn spend(&mut self, ui: &mut Ui, place: Rect, cost: bool) -> f32 {
        let (left, right, top, width) = (place.left(), place.right(), place.top(), place.width());
        let days = self.usage_days();
        let again =
            icon_button(ui, square(right - 28.0, top, 28.0), "Refresh usage", icons::REFRESH_CW, 14.0, theme::muted());
        let on = PERIODS.iter().position(|(known, _)| *known == days).unwrap_or(2);
        let commands = ["usage.period.day", "usage.period.week", "usage.period.month", "usage.period.quarter"];
        let hints = std::array::from_fn::<_, 4, _>(|i| self.with_keys(PERIODS[i].1, commands[i]));
        let chosen = segments(ui, right - 36.0, top, &PERIODS.map(|(_, name)| name), on, &hints);
        let fresh = again.clicked();
        if let Some(chosen) = chosen {
            self.stored.usage_days = PERIODS[chosen].0;
            self.read_spend(true, false);
        } else if fresh {
            self.read_spend(true, true);
        }
        let spend = &self.pages.spend;
        let painter = ui.painter().clone();
        let format = if cost { dollars } else { tokens };
        let Some(sum) = &spend.summary else {
            let words = match &spend.problem {
                Some(problem) => format!("Costs and tokens could not be read. {problem}"),
                None => "Reading your usage…".into(),
            };
            let words = sm(theme::muted()).wrap(&painter, &words, width);
            theme::label(ui, pos2(left, top + 48.0), words, theme::muted());
            return top + 120.0;
        };
        // What stands there is from another period, or is still being read.
        let pale = if spend.loading || sum.days != days { 0.4 } else { 1.0 };
        let whole = format(sum.whole.of(cost));
        sm(tint(theme::text(), pale)).size(36.0, 40.0).weight(600.0).label(ui, pos2(left, top), &whole);
        let s = if sum.sessions == 1 { "" } else { "s" };
        let about = if cost { " · estimate at API prices" } else { "" };
        let sessions = format!("{} session{s}{about}", grouped(sum.sessions));
        xs(tint(theme::muted(), pale)).label(ui, pos2(left, top + 44.0), &sessions);
        let mut y = top + 92.0;
        if sum.models.is_empty() {
            let room = Rect::from_min_size(pos2(left, y), vec2(width, 280.0));
            if spend.loading {
                crate::light::loading(ui, room, "Reading your usage…");
            } else {
                let words = "What your agents use shows up here.";
                crate::mascot::state(ui, room, crate::mascot::Scene::Chart, "Nothing used in this period", words);
            }
            y += 280.0 + 32.0;
        } else {
            y = chart(ui, pos2(left, y), width, sum, cost) + 32.0;
            sm(theme::text()).weight(500.0).label(ui, pos2(left, y), "Models");
            y += 24.0;
            let mut models: Vec<&Model> = sum.models.iter().collect();
            // Models without a price stand in the order of their tokens.
            let order = |model: &Model| (model.amount.of(cost), model.amount.tokens);
            models.sort_by(|a, b| order(b).partial_cmp(&order(a)).unwrap_or(std::cmp::Ordering::Equal));
            let most = models.first().map_or(0.0, |model| model.amount.of(cost));
            // A button for one more line would take as much room as the line.
            let more = models.len() > SHOWN_MODELS + 1;
            let count = if more && !spend.all_models { SHOWN_MODELS } else { models.len() };
            for model in &models[..count] {
                let (_, color, driver) = kind(&model.provider);
                let (icon, tone) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
                icon.brand_or_icon(&painter, pos2(left + 7.0, y + 18.0), 14.0, tone);
                sm(theme::text()).fit(ui, pos2(left + 22.0, y + 8.0), &model.name, width - 260.0);
                let track = Rect::from_min_size(pos2(right - 224.0, y + 15.0), vec2(128.0, 6.0));
                theme::fill(&painter, track, 3.0, tint(theme::text(), 0.1));
                let share = if most > 0.0 { (model.amount.of(cost) / most) as f32 } else { 0.0 };
                if share > 0.0 {
                    theme::fill(&painter, track.with_max_x(track.left() + 128.0 * share), 3.0, color);
                }
                let unknown = cost && model.records > 0 && model.unpriced >= model.records;
                let words = if unknown { "No price".into() } else { format(model.amount.of(cost)) };
                let words = sm(if unknown { theme::muted() } else { theme::text() }).lay(&painter, &words, 90.0);
                theme::label(ui, pos2(right - words.size().x, y + 8.0), words, theme::text());
                y += 36.0;
            }
            if more {
                let all = spend.all_models;
                let words = if all { "Show fewer".into() } else { format!("Show all {}", models.len()) };
                let words = xs(theme::muted()).weight(500.0).lay(&painter, &words, 160.0);
                let place = Rect::from_min_size(pos2(left, y + 2.0), words.size() + vec2(14.0, 8.0));
                let response = ui.interact(place, ui.scope_id().with("all models"), Sense::click());
                if response.hovered() {
                    theme::fill(&painter, place, 6.0, theme::hover());
                }
                painter.galley(place.min + vec2(7.0, 4.0), words, theme::muted());
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.pages.spend.all_models = !all;
                }
                y += 30.0;
            }
            y += 28.0;
        }
        let spend = &self.pages.spend;
        let notes = spend.summary.iter().flat_map(|sum| &sum.notes).chain(&spend.problem);
        for note in notes {
            let words = xs(theme::muted()).wrap(&painter, note, width);
            let height = words.size().y;
            theme::label(ui, pos2(left, y), words, theme::muted());
            y += height + 8.0;
        }
        y
    }

    /// Nothing is read before the person said which agents may be.
    fn usage_question(&mut self, ui: &mut Ui, area: Rect, questions: &[(String, String)]) {
        let height = 92.0 + questions.len() as f32 * 63.0 + 52.0;
        let left = area.center().x - 192.0;
        let top = area.top() + ((area.height() - height) / 2.0).max(12.0);
        let painter = ui.painter().clone();
        sm(theme::text()).size(20.0, 27.5).weight(600.0).label(ui, pos2(left, top), "Show agent usage?");
        let about = "Slop Factory reads these from each agent, system-wide. Pick which agents to allow.";
        let about = sm(theme::muted()).wrap(&painter, about, 384.0);
        theme::label(ui, pos2(left, top + 31.5), about, theme::muted());
        let list = Rect::from_min_size(pos2(left, top + 92.0), vec2(384.0, questions.len() as f32 * 63.0));
        theme::fill(&painter, list, 12.0, theme::popup_card());
        for (place, (account, driver)) in questions.iter().enumerate() {
            let row = list.top() + place as f32 * 63.0;
            if place > 0 {
                theme::rule(&painter, list.left(), list.right(), row, theme::border());
            }
            let (icon, tone) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
            icon.brand_or_icon(&painter, pos2(left + 24.0, row + 31.5), 20.0, tone);
            let name = self.config.account_name(account);
            sm(theme::text()).weight(500.0).fit(ui, pos2(left + 46.0, row + 12.0), &name, 270.0);
            let reads = if driver == "claudeAgent" { "Session history and sign-in" } else { "Session history" };
            xs(theme::muted()).label(ui, pos2(left + 46.0, row + 34.0), reads);
            let on = !self.pages.spend.declined.contains(account);
            if switch(ui, pos2(list.right() - 44.0, row + 22.0), account, on).clicked() {
                if on {
                    self.pages.spend.declined.insert(account.clone());
                } else {
                    self.pages.spend.declined.remove(account);
                }
            }
        }
        let line = list.bottom() + 20.0;
        let allow = Rect::from_min_size(pos2(list.right() - 61.0, line), vec2(61.0, 32.0));
        let deny = Rect::from_min_size(pos2(allow.left() - 107.0, line), vec2(99.0, 32.0));
        let any = questions.iter().any(|(account, _)| !self.pages.spend.declined.contains(account));
        let allows = button(ui, allow, "Allow", "Allow", true).clicked() && any;
        let denies = button(ui, deny, "Don't allow", "Don't allow", false).clicked();
        if !allows && !denies {
            return;
        }
        for (account, _) in questions {
            let yes = allows && !self.pages.spend.declined.contains(account);
            let answer = if yes { "allowed" } else { "denied" };
            self.change_account(account, |instance| instance["usageAccess"] = answer.into());
        }
        self.pages.spend.summary = None;
        self.read_spend(true, false);
    }
}

/// The curves of the providers over the period. Gives where the plot with its names ends.
fn chart(ui: &Ui, at: Pos2, width: f32, sum: &Summary, cost: bool) -> f32 {
    let painter = ui.painter();
    let format = if cost { dollars } else { tokens };
    let mut providers: Vec<(&str, f64)> = sum.by_provider.iter().map(|(name, it)| (&**name, it.of(cost))).collect();
    providers.retain(|(name, _)| sum.by_provider[*name] != Amount::default());
    providers.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut top = at.y;
    if providers.len() > 1 {
        let mut x = at.x;
        for (name, value) in &providers {
            let (label, color, _) = kind(name);
            painter.circle_filled(pos2(x + 4.0, top + 8.0), 4.0, color);
            x += 14.0;
            x += xs(theme::muted()).label(ui, pos2(x, top), label).rect.width() + 6.0;
            x += xs(theme::text()).weight(500.0).label(ui, pos2(x, top), &format(*value)).rect.width() + 20.0;
        }
        top += 32.0;
    }
    let plot = Rect::from_min_max(pos2(at.x + LABELS, top), pos2(at.x + width, top + PLOT));
    let value = |name: &str, period: &str| {
        sum.series.get(name).and_then(|series| series.get(period)).map_or(0.0, |amount| amount.of(cost))
    };
    let all = providers.iter().flat_map(|(name, _)| sum.periods.iter().map(|period| value(name, period)));
    let (end, lines) = scale(all.fold(0.0, f64::max), if cost { 0.01 } else { 1.0 });
    let height = |value: f64| {
        let share = if end == 0.0 { 0.0 } else { (value / end) as f32 };
        plot.bottom() - share * (PLOT - PLOT_TOP)
    };
    let small = |color| xs(color).size(10.0, 14.0);
    for line in lines {
        let y = height(line);
        theme::rule(painter, plot.left(), plot.right(), y - 0.5, theme::border());
        let words = small(theme::muted()).lay(painter, &if line == 0.0 { "0".into() } else { format(line) }, LABELS);
        theme::label(ui, pos2(plot.left() - 8.0 - words.size().x, y - 7.0), words, theme::muted());
    }
    let step = plot.width() / (sum.periods.len().max(2) - 1) as f32;
    let curves: Vec<_> = providers
        .iter()
        .map(|(name, _)| {
            let points = sum.periods.iter().enumerate();
            let points: Vec<Pos2> =
                points.map(|(place, it)| pos2(plot.left() + place as f32 * step, height(value(name, it)))).collect();
            (kind(name).1, curve(&points))
        })
        .collect();
    for (color, line) in &curves {
        painter.add(below(line, plot.bottom(), tint(*color, 0.12)));
    }
    for (color, line) in curves {
        painter.line(line, Stroke::new(2.0, color));
    }
    let count = sum.periods.len();
    let name = |place: usize| sum.periods.get(place).map(|it| period_name(it).to_uppercase()).unwrap_or_default();
    let words =
        [0, count / 2, count.saturating_sub(1)].map(|place| small(theme::muted()).lay(painter, &name(place), 80.0));
    let middle = (plot.left() + words[0].size().x + plot.right() - words[2].size().x - words[1].size().x) / 2.0;
    let places = [plot.left(), middle, plot.right() - words[2].size().x];
    for (words, x) in words.into_iter().zip(places) {
        theme::label(ui, pos2(x, plot.bottom() + 4.0), words, theme::muted());
    }
    if let Some(pointer) = ui.input(|input| input.pointer.hover_pos()).filter(|at| plot.contains(*at))
        && ui.rect_contains_pointer(plot)
        && count > 0
    {
        let place = (((pointer.x - plot.left()) / step).round() as usize).min(count - 1);
        let x = plot.left() + place as f32 * step;
        painter.vline(x, plot.top() + PLOT_TOP..=plot.bottom(), Stroke::new(1.0, theme::muted()));
        let rows: Vec<_> = providers.iter().map(|(name, _)| (*name, value(name, &sum.periods[place]))).collect();
        hint(ui, plot, pointer, &period_name(&sum.periods[place]), &rows, format);
    }
    plot.bottom() + 18.0
}

fn hint(ui: &Ui, plot: Rect, pointer: Pos2, name: &str, rows: &[(&str, f64)], format: fn(f64) -> String) {
    let painter = ui.painter();
    let total = xs(theme::text()).lay(painter, &format(rows.iter().map(|(_, value)| value).sum()), 90.0);
    let lines: Vec<_> = rows
        .iter()
        .map(|(name, value)| (kind(name), xs(theme::text()).lay(painter, &format(*value), 90.0)))
        .map(|((label, _, driver), value)| (xs(theme::muted()).lay(painter, label, 120.0), driver, value))
        .collect();
    let wide = lines.iter().map(|(label, _, value)| label.size().x + value.size().x + 50.0);
    let size = vec2(wide.fold(144.0, f32::max), 57.0 + lines.len() as f32 * 16.0);
    let mut at = pointer + vec2(12.0, 12.0);
    if at.x + size.x > plot.right() {
        at.x = pointer.x - 12.0 - size.x;
    }
    if at.y + size.y > plot.bottom() {
        at.y = (pointer.y - 12.0 - size.y).max(plot.top());
    }
    let card = Rect::from_min_size(at, size);
    theme::float(painter, card, 12.0);
    xs(theme::muted()).at(painter, at + vec2(11.0, 9.0), name);
    let mut y = at.y + 29.0;
    for (label, driver, value) in lines {
        let (icon, tone) = brand(driver).unwrap_or((icons::BOT, theme::muted()));
        icon.brand_or_icon(painter, pos2(at.x + 17.0, y + 8.0), 12.0, tone);
        painter.galley(pos2(at.x + 29.0, y), label, theme::muted());
        painter.galley(pos2(card.right() - 11.0 - value.size().x, y), value, theme::text());
        y += 16.0;
    }
    theme::rule(painter, card.left() + 11.0, card.right() - 11.0, y + 4.0, theme::border());
    xs(theme::muted()).at(painter, pos2(at.x + 11.0, y + 8.0), "Total");
    painter.galley(pos2(card.right() - 11.0 - total.size().x, y + 8.0), total, theme::text());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_in_the_web_app() {
        let words = [0.0, 950.0, 1_234.0, 12_345.0, 999_999.0, 4_500_000.0, 19_004_000.0, 6e6].map(tokens);
        assert_eq!(words, ["0", "950", "1.23K", "12.3K", "1M", "4.50M", "19M", "6M"]);
        assert_eq!([0.0, 1234.5, 0.004].map(dollars), ["$0.00", "$1,234.50", "$0.00"]);
    }

    #[test]
    fn the_scale_ends_above_the_highest_point() {
        assert_eq!(scale(4.4, 1.0), (6.0, vec![0.0, 2.0, 4.0, 6.0]));
        assert_eq!(scale(0.0, 1.0), (0.0, vec![0.0]));
        assert_eq!(scale(0.02, 0.01).1.len(), 3);
    }

    #[test]
    fn curves_stay_between_their_points() {
        let points = [pos2(0.0, 0.0), pos2(10.0, 8.0), pos2(20.0, 8.0), pos2(30.0, 2.0)];
        let line = curve(&points);
        assert!(line.iter().all(|point| (0.0..=8.001).contains(&point.y)));
        assert_eq!(line.last(), Some(&points[3]));
        assert_eq!(curve(&points[..1]), [points[0]]);
    }

    #[test]
    fn buckets_are_added_up() {
        let bucket = |day: &str, model: &str, output: u64| {
            json!({ "day": day, "provider": "claude", "model": model, "costUsd": 0.5, "records": 2, "unpricedRecords": 0,
                "totals": { "uncachedInputTokens": 1, "cachedInputTokens": 2, "cacheCreationTokens": 3, "outputTokens": output, "reasoningTokens": 99 } })
        };
        let answer = json!({
            "buckets": [bucket("2026-12-01", "a", 4), bucket("2026-12-02", "a", 14), bucket("2026-12-02", "b", 4)],
            "sources": [{ "distinctSessions": 3, "status": "ok", "message": null }],
            "accessRequests": [{ "instanceId": "codex", "driver": "codex" }],
        });
        let sum = read(&answer, 7, Vec::new());
        assert_eq!(sum.whole, Amount { cost: 1.5, tokens: 40.0 });
        assert_eq!((sum.sessions, sum.models.len(), sum.models[0].records), (3, 2, 4));
        assert_eq!(sum.series["claude"]["2026-12-02"].tokens, 30.0);
        assert_eq!(sum.questions, [("codex".to_owned(), "codex".to_owned())]);
    }

    #[test]
    fn a_period_ends_today_and_a_day_has_its_hours() {
        let now = Local::now();
        let (week, days) = period(7, now);
        assert_eq!((days.len(), Some(&*days[6])), (7, week["untilDay"].as_str()));
        let (day, hours) = period(1, now);
        assert_eq!(Some(&*hours[0]), day["sinceTime"].as_str());
        assert_eq!(hours.len(), 24);
        assert_eq!(day["resolution"], "hour");
    }
}
