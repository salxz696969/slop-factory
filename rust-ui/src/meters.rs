//! The line below the list of agents: how much of the plan is used, how busy the computer is, and what else the person
//! chose from `STATS`, each a small part with a number.

use crate::app::App;
use crate::limits;
use crate::model::{Group, Thread};
use crate::reader::Hint;
use crate::theme::{self, Icon, icons, rgb, tint, xs};
use eframe::egui::{self, Color32, Painter, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// From how many percent on a bar has its color, and one step further the next.
fn steps() -> [(f64, Color32); 4] {
    let seen = theme::seen;
    [(0.0, theme::success()), (60.0, seen(rgb(0xfdc700))), (80.0, seen(rgb(0xff8904))), (90.0, theme::error())]
}
/// A color goes back only so many points below its step, so that it does not flicker.
const BACK: f64 = 3.0;

/// All that can stand there, in this order: the word in the settings, and the name.
pub const STATS: [(&str, &str); 11] = [
    ("five", "5-hour limit"),
    ("week", "7-day limit"),
    ("context", "Context"),
    ("cost", "Cost today"),
    ("tokens", "Tokens today"),
    ("agents", "Agents working"),
    ("ram", "RAM"),
    ("cpu", "CPU"),
    ("gpu", "GPU"),
    ("network", "Network"),
    ("disk", "Disk"),
];

/// How much higher the foot of the list is with each more line.
pub const LINE: f32 = 26.0;
const ICON: f32 = 15.0;
const BAR: egui::Vec2 = vec2(5.0, 16.0);
const INSIDE: f32 = 5.0;
const WORD: f32 = 3.4;
const BETWEEN: f32 = 16.0;

/// A share from 0 to 1, and which of the `steps` it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    share: f64,
    step: usize,
}

impl Load {
    fn after(before: Option<Load>, share: f64) -> Self {
        let share = share.clamp(0.0, 1.0);
        let percent = (share * 100.0).round();
        let reached = |back: f64| steps().iter().rposition(|(from, _)| percent > from - back).unwrap_or(0);
        // The percent is a whole number, so half a point less is the step itself.
        let step = before.map_or(0, |before| before.step).min(reached(BACK)).max(reached(0.5));
        Self { share, step }
    }

    fn color(self) -> Color32 {
        steps()[self.step].1
    }

    fn is_full(self) -> bool {
        self.step + 1 == steps().len()
    }

    fn percent(self) -> String {
        format!("{:.0}%", self.share * 100.0)
    }
}

/// The last answer of the server.
#[derive(Clone, Default)]
pub struct Host {
    pub free: f64,
    pub total: f64,
    ram: Option<Load>,
    cpu: Option<Load>,
    /// How fast the processor is now.
    megahertz: Option<f64>,
    gpu: Option<Load>,
    disk: Option<Load>,
    /// Such as `C:`, and its free bytes.
    drive: Option<(String, f64)>,
    network: Option<Network>,
}

#[derive(Clone, Debug, PartialEq)]
enum Network {
    Offline,
    /// Bytes received and sent per second, which are not known yet for a card that was just connected.
    On {
        is_wifi: bool,
        rates: Option<(f64, f64)>,
    },
}

impl Network {
    fn read(answer: &Value) -> Option<Self> {
        let is_wifi = match answer["kind"].as_str()? {
            "offline" => return Some(Self::Offline),
            "wifi" => true,
            "lan" => false,
            _ => return None,
        };
        let rate = |name: &str| answer[name].as_f64();
        Some(Self::On { is_wifi, rates: rate("receivedBytesPerSecond").zip(rate("sentBytesPerSecond")) })
    }
}

impl Host {
    pub fn after(before: &Host, answer: &Value) -> Self {
        let number = |name: &str| answer[name].as_f64();
        let disk = &answer["systemDisk"];
        let (free, total) = (number("availableMemoryBytes").unwrap_or(0.0), number("totalMemoryBytes").unwrap_or(0.0));
        Self {
            free,
            total,
            ram: (total > 0.0).then(|| Load::after(before.ram, (total - free) / total)),
            cpu: number("cpuUtilization").map(|share| Load::after(before.cpu, share)),
            megahertz: number("cpuMegahertz").filter(|speed| *speed > 0.0),
            gpu: number("gpuUtilization").map(|share| Load::after(before.gpu, share)),
            disk: disk["utilization"].as_f64().map(|share| Load::after(before.disk, share)),
            drive: disk["drive"].as_str().map(str::to_owned).zip(disk["freeBytes"].as_f64()),
            network: Network::read(&answer["network"]),
        }
    }
}

fn gigabytes(bytes: f64) -> String {
    format!("{:.1}", bytes / f64::from(1 << 30))
}

/// The same text with the widest digits.
fn widest(text: &str) -> String {
    text.chars().map(|sign| if sign.is_ascii_digit() { '8' } else { sign }).collect()
}

/// `0 KB/s`, `4.2 KB/s`, `340 KB/s` or `1.2 MB/s`, as number and unit.
fn speed(bytes: f64) -> (String, &'static str) {
    let short = |value: f64| {
        let digits = usize::from((0.05..99.95).contains(&value));
        format!("{value:.digits$}")
    };
    let kilobytes = bytes / 1_000.0;
    match kilobytes {
        ..9.95 => (short(kilobytes), "KB/s"),
        ..999.5 => (format!("{kilobytes:.0}"), "KB/s"),
        _ => (short(kilobytes / 1_000.0), "MB/s"),
    }
}

/// How high the bar of the network is: empty at 10 KB/s, full at 100 MB/s, and each step of ten times as much is as large.
fn traffic(bytes: f64) -> f64 {
    ((bytes / 10_000.0).max(1.0).log10() / 4.0).min(1.0)
}

/// One part of the bar. Each text has the widest one it usually is, so that the parts after it stay where they are.
struct Meter {
    /// Of `STATS`.
    id: &'static str,
    icon: Icon,
    /// Stands there instead of the icon.
    label: Option<&'static str>,
    name: &'static str,
    /// Without a share there is only the name, in gray.
    fill: Option<f64>,
    color: Color32,
    /// The line around the track, which shows how high the bar can be.
    edge: Color32,
    is_full: bool,
    number: String,
    /// What stands behind the number only moves for a longer one than this.
    number_usual: String,
    number_room: String,
    /// What belongs to the number and stays with it.
    unit: &'static str,
    unit_room: &'static str,
    /// What gives way first.
    more: String,
    more_room: String,
    about: String,
}

impl Meter {
    fn of(id: &'static str, icon: Icon, name: &'static str, load: Load) -> Self {
        Self {
            id,
            icon,
            label: None,
            name,
            fill: Some(load.share),
            color: load.color(),
            edge: theme::muted(),
            is_full: load.is_full(),
            number: load.percent(),
            number_usual: "88%".into(),
            number_room: "100%".into(),
            unit: "",
            unit_room: "",
            more: String::new(),
            more_room: String::new(),
            about: format!("{name}: {} in use", load.percent()),
        }
    }

    /// Only a number.
    fn count(id: &'static str, icon: Icon, name: &'static str, number: String) -> Self {
        let about = format!("{name}: {number}");
        let room = widest(&number);
        let quiet = Self::of(id, icon, name, Load::default());
        Self { fill: None, number_usual: room.clone(), number_room: room, number, about, ..quiet }
    }

    /// Draws it from `left` on, and gives how wide it is. An invisible painter only measures.
    fn draw(&self, painter: &Painter, left: f32, line: f32, room: Room) -> f32 {
        let alarm = |quiet| if self.is_full { theme::error_text() } else { quiet };
        let mut x = left;
        if let Some(label) = self.label {
            x += xs(alarm(theme::muted())).weight(600.0).at(painter, pos2(x, line), label) + INSIDE;
        } else {
            let middle = Icon::settled(painter, pos2(x + ICON / 2.0, line + 8.0), ICON);
            self.icon.draw(painter, middle, ICON, alarm(theme::muted()));
            x += ICON + INSIDE;
        }
        if self.fill.is_none() && self.number.is_empty() {
            let name = |color| xs(color).weight(500.0).at(painter, pos2(x, line), self.name);
            return if room.names { x + name(theme::muted()) - left } else { ICON };
        }
        if room.names && self.label.is_none() {
            x += xs(theme::text()).weight(500.0).at(painter, pos2(x, line), self.name) + INSIDE;
        }
        if let Some(fill) = self.fill {
            upright(painter, pos2(x, line), fill, self.color, self.edge);
            x += BAR.x + INSIDE;
        }
        let strong = xs(alarm(theme::text())).weight(600.0);
        let quiet = xs(theme::muted()).weight(500.0);
        let width = |style: theme::Type, text: &str| style.lay(painter, text, f32::INFINITY).size().x;
        let begin = x;
        let mut end = begin + width(strong, &self.number_room);
        x += strong.at(painter, pos2(x, line), &self.number);
        if !self.unit_room.is_empty() {
            end += WORD + width(quiet, self.unit_room);
            x += WORD + quiet.at(painter, pos2(x + WORD, line), self.unit);
        }
        if room.more && !self.more.is_empty() {
            let after = x.max(begin + width(strong, &self.number_usual)) + WORD;
            x = after + quiet.at(painter, pos2(after, line), &self.more);
            end += WORD + width(quiet, &self.more_room);
        }
        end.max(x) - left
    }
}

/// The color of a bar and of the line around it on the bottom bar, also under the mouse.
fn on_bar(color: Color32) -> (Color32, Color32) {
    let lit = theme::surface().blend(theme::hover());
    let shown = |color| theme::readable(color, lit, theme::FOR_ICONS);
    (shown(color), shown(theme::mix(theme::muted(), 0.4, theme::surface())))
}

/// A bar that fills from below.
fn upright(painter: &Painter, at: egui::Pos2, share: f64, color: Color32, edge: Color32) {
    use egui::emath::GuiRounding as _;
    let track = Rect::from_min_size(at.round_to_pixels(painter.pixels_per_point()), BAR);
    let round = BAR.x / 2.0;
    painter.rect_filled(track, round, tint(theme::muted(), 0.25));
    painter.rect_stroke(track, round, (1.0, edge), egui::StrokeKind::Outside);
    if share > 0.0 {
        let high = (BAR.y * share as f32).max(2.0);
        // Below its own width it is the end of the track.
        let fill = track.with_min_y(track.bottom() - high.max(BAR.x));
        let seen = track.with_min_y(track.bottom() - high).expand2(vec2(1.0, 0.0));
        painter.with_clip_rect(seen.intersect(painter.clip_rect())).rect_filled(fill, round, color);
    }
}

/// What there is room for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    more: bool,
    names: bool,
}

/// How the parts stand: beside each other, or without their names in columns on several lines.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    room: Room,
    /// How far each part of a line is from the next.
    columns: Vec<f32>,
    lines: usize,
}

/// Leaves out what stands behind the numbers, then the names, and then takes more lines, with what stands
/// behind the numbers if there is room. The last line can be shorter
/// than those over it: `most` has the width of both. `width` is how wide a part is.
fn plan(parts: usize, most: [f32; 2], width: impl Fn(Room, usize) -> f32) -> Plan {
    let steps = |room| (0..parts).map(|part| width(room, part) + BETWEEN).collect::<Vec<_>>();
    let long = |columns: &[f32]| columns.iter().sum::<f32>() - BETWEEN;
    for (more, names) in [(true, true), (false, true), (false, false)] {
        let room = Room { more, names };
        let columns = steps(room);
        if long(&columns) <= most[1] {
            return Plan { room, columns, lines: 1 };
        }
    }
    let below = |more: bool| {
        let room = Room { more, names: false };
        let steps = steps(room);
        let columns = |each: usize| {
            let widest = |place| steps.iter().skip(place).step_by(each).copied().fold(0.0, f32::max);
            (0..each).map(widest).collect::<Vec<f32>>()
        };
        // Where the end of it does not fit on the last line, that one stays empty.
        let lines = |columns: &[f32]| {
            let last = (parts - 1) % columns.len() + 1;
            parts.div_ceil(columns.len()) + usize::from(long(&columns[..last]) > most[1])
        };
        let fitting = (2..parts).map(columns).filter(|columns| long(columns) <= most[0]);
        let columns = std::iter::once(columns(1)).chain(fitting).min_by_key(|columns| lines(columns));
        let columns = columns.unwrap_or_default();
        Plan { room, lines: lines(&columns), columns }
    };
    // The words stay when they cost no line.
    let (bare, full) = (below(false), below(true));
    if full.lines <= bare.lines && long(&full.columns) <= most[0] { full } else { bare }
}

impl Host {
    fn meters(&self) -> Vec<Meter> {
        let ram = self.ram.map(|load| {
            let (used, total) = (gigabytes(self.total - self.free), gigabytes(self.total));
            let about = format!("RAM: {used} of {total} GB in use");
            let more = format!("of {total}");
            Meter {
                number_usual: widest(&total),
                number_room: widest(&total),
                number: used,
                unit: "GB",
                unit_room: "GB",
                more_room: more.clone(),
                more,
                about,
                ..Meter::of("ram", icons::MEMORY_STICK, "RAM", load)
            }
        });
        let cpu = self.cpu.map(|load| {
            let meter = Meter::of("cpu", icons::CPU, "CPU", load);
            let Some(speed) = self.megahertz.map(|speed| format!("{:.1} GHz", speed / 1_000.0)) else { return meter };
            let about = format!("{}, at {speed}", meter.about);
            Meter { more_room: widest(&speed), more: speed, about, ..meter }
        });
        let gpu = self.gpu.map(|load| Meter::of("gpu", icons::GPU, "GPU", load));
        let disk = self.disk.map(|load| {
            let free = self.drive.as_ref();
            let free = free.map(|(drive, free)| format!("\n{} GB free on {drive}", gigabytes(*free)));
            let about = format!("Disk: {} busy{}", load.percent(), free.unwrap_or_default());
            Meter { about, ..Meter::of("disk", icons::HARD_DRIVE, "Disk", load) }
        });
        let network = self.network.as_ref().map(Network::meter);
        [ram, cpu, gpu, network, disk].into_iter().flatten().collect()
    }
}

impl Network {
    fn meter(&self) -> Meter {
        // Much traffic is not a problem, so this one is always green.
        let quiet = Meter::of("network", icons::WIFI, "Wi-Fi", Load::default());
        let Self::On { is_wifi, rates } = self else {
            let about = "Offline: no Wi-Fi and no cable".into();
            return Meter { icon: icons::WIFI_OFF, name: "Offline", fill: None, about, ..quiet };
        };
        let (icon, name) = if *is_wifi { (icons::WIFI, "Wi-Fi") } else { (icons::ETHERNET_PORT, "LAN") };
        let sum = rates.map(|(received, sent)| received + sent);
        let (number, unit) = sum.map(speed).unwrap_or_default();
        let about = rates.map(|(received, sent)| {
            let words = |bytes| {
                let (number, unit) = speed(bytes);
                format!("{number} {unit}")
            };
            format!("{name}: {} received\n{} sent", words(received), words(sent))
        });
        Meter {
            icon,
            name,
            fill: Some(sum.map_or(0.0, traffic)),
            number,
            number_usual: "88.8".into(),
            number_room: "88.8".into(),
            unit,
            unit_room: "MB/s",
            about: about.unwrap_or_else(|| format!("{name}: connected")),
            ..quiet
        }
    }
}

impl App {
    /// The limits of the account of the message box, or of the first account that has some.
    fn limit_meters(&self) -> Vec<Meter> {
        let chosen = self.chosen_model().instance_id;
        let others = self.config.providers.iter().filter_map(|it| it["instanceId"].as_str());
        let found = std::iter::once(chosen.as_str()).chain(others).find_map(|id| {
            let groups = self.groups_of(id);
            limits::front(&groups)?;
            Some((id.to_owned(), groups))
        });
        let Some((account, groups)) = found else { return Vec::new() };
        let readings = limits::front(&groups).map(|group| group.readings.as_slice()).unwrap_or_default();
        let named = [("five", "session", "5h", "5-hour limit"), ("week", "weekly", "7d", "7-day limit")];
        let meter = |(id, kind, label, name)| {
            let reading = readings.iter().find(|reading| reading.is(kind))?;
            let load = Load::after(None, f64::from(reading.used) / 100.0);
            let more = reading.left.clone().unwrap_or_default();
            let resets = reading.left.as_ref().map(|left| format!(", resets in {left}")).unwrap_or_default();
            let about = format!("{name}: {} used{resets}\n{}", load.percent(), self.config.account_name(&account));
            let more_room = widest(&more);
            Some(Meter { label: Some(label), more, more_room, about, ..Meter::of(id, icons::GAUGE, name, load) })
        };
        named.into_iter().filter_map(meter).collect()
    }

    /// What the person chose and what there is a number for.
    fn stats(&self) -> Vec<Meter> {
        let wanted = |id: &str| self.stored.look.stats.iter().any(|it| it == id);
        let mut all = self.host.meters();
        if wanted("five") || wanted("week") {
            all.extend(self.limit_meters());
        }
        if let Some((used, size)) = self.conversation.usage.filter(|(_, size)| *size > 0) {
            let load = Load::after(None, used as f64 / size as f64);
            let about = format!("Context: {} used by this chat", load.percent());
            all.push(Meter { about, ..Meter::of("context", icons::MESSAGES_SQUARE, "Context", load) });
        }
        let cost = self.today.words(true).map(|it| Meter::count("cost", icons::COINS, "Cost today", it));
        let tokens = self.today.words(false).map(|it| Meter::count("tokens", icons::HASH, "Tokens today", it));
        all.extend(cost.into_iter().chain(tokens));
        if wanted("agents") {
            let works = |it: &&Thread| it.group() == Group::Working && (it.is_listed() || it.outside.is_some());
            let count = self.shell.threads.values().filter(works).count();
            all.push(Meter::count("agents", icons::BOT, "Agents working", count.to_string()));
        }
        all.retain(|meter| wanted(meter.id));
        all.sort_by_key(|meter| STATS.iter().position(|(id, _)| *id == meter.id));
        all
    }

    /// How many lines they take, with so much room on the lines over the last one, and on the last one.
    pub fn meter_lines(&self, painter: &Painter, most: [f32; 2]) -> usize {
        plan_of(&self.stats(), painter, most).lines
    }

    /// Draws them. `last` is where the last line begins, and nothing on it goes beyond `end`. A click on one opens what
    /// it is about, and with the other button one chooses what stands there.
    pub fn meters(&mut self, ui: &mut Ui, last: egui::Pos2, most: [f32; 2], end: f32) {
        let mut meters = self.stats();
        if meters.is_empty() {
            return;
        }
        for meter in &mut meters {
            (meter.color, meter.edge) = on_bar(meter.color);
        }
        let painter = &ui.painter().clone();
        let plan = plan_of(&meters, painter, most);
        let (mut machine, mut whole): (Option<egui::Response>, Option<egui::Response>) = (None, None);
        let mut opens = None;
        let mut x = last.x + EDGE;
        for (number, meter) in meters.iter().enumerate() {
            let (line, place) = (number / plan.columns.len(), number % plan.columns.len());
            if place == 0 {
                x = last.x + EDGE;
            }
            let at = pos2(x, last.y - (plan.lines - 1 - line) as f32 * LINE);
            let wide = meter.draw(&unseen(painter), at.x, at.y, plan.room);
            x += plan.columns[place];
            if line + 1 == plan.lines && at.x + wide > end {
                continue;
            }
            let rect = Rect::from_min_size(at - vec2(EDGE, 5.0), vec2(wide + 2.0 * EDGE, LINE));
            let response = ui.interact(rect, ui.scope_id().with(("meter", meter.id)), Sense::click());
            if response.hovered() {
                theme::fill(painter, rect, 8.0, theme::hover());
            }
            meter.draw(painter, at.x, at.y, plan.room);
            crate::keyboard::ring(painter, &response, 8.0);
            crate::keyboard::named(ui, &response, meter.name);
            let mut response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if !self.memory.is_open() {
                response = response.hint(&meter.about);
            }
            if response.clicked() {
                opens = Some(meter.id);
            }
            if matches!(meter.id, "ram" | "cpu" | "gpu" | "network" | "disk") {
                machine = Some(match machine {
                    Some(all) => all | response.clone(),
                    None => response.clone(),
                });
            }
            whole = Some(match whole {
                Some(all) => all | response,
                None => response,
            });
        }
        if let Some(machine) = machine {
            self.memory_menu(&machine);
        }
        match opens {
            Some("five" | "week") => drop(self.run_command(ui, "usage.limits")),
            Some("cost") => drop(self.run_command(ui, "usage.cost")),
            Some("tokens") => drop(self.run_command(ui, "usage.tokens")),
            Some("context") => self.composer.opens = Some("context"),
            Some("agents") => self.show_all_projects(true),
            _ => {}
        }
        if let Some(whole) = whole {
            self.stats_menu(&whole);
        }
    }

    fn stats_menu(&mut self, response: &egui::Response) {
        let menu = egui::Popup::context_menu(response).id(response.id.with("choose"));
        let menu = menu.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        menu.frame(crate::title_menu::frame()).show(|ui| {
            ui.set_width(190.0);
            for (id, name) in STATS {
                let on = self.stored.look.stats.iter().any(|it| it == id);
                if crate::bar::menu_choice(ui, on.then_some(icons::CHECK), name, false).clicked() {
                    self.toggle_stat(id);
                }
            }
        });
    }
}

/// The room beside a part that belongs to it for the mouse.
const EDGE: f32 = 8.0;

/// A painter that only measures.
fn unseen(painter: &Painter) -> Painter {
    let mut unseen = painter.clone();
    unseen.set_invisible();
    unseen
}

fn plan_of(meters: &[Meter], painter: &Painter, most: [f32; 2]) -> Plan {
    let unseen = unseen(painter);
    plan(meters.len(), most.map(|most| most - 2.0 * EDGE), |room, part| meters[part].draw(&unseen, 0.0, 0.0, room))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_color_begins_at_its_step_and_ends_three_points_below() {
        let mut load = None;
        let mut step = |percent: f64| {
            load = Some(Load::after(load, percent / 100.0));
            load.unwrap().step
        };
        let up = [0.0, 59.4, 59.6, 79.0, 80.0, 89.0, 90.0, 100.0].map(&mut step);
        assert_eq!(up, [0, 0, 1, 1, 2, 2, 3, 3]);
        let down = [88.0, 87.0, 78.0, 77.0, 58.0, 57.0, 59.0, 60.0, 0.0].map(&mut step);
        assert_eq!(down, [3, 2, 2, 1, 1, 0, 0, 1, 0]);
        assert_eq!(Load::after(None, 0.88).step, 2, "without a color before it");
        assert!(Load::after(None, 0.9).is_full());
    }

    #[test]
    fn every_bar_and_its_track_stand_out() {
        for (_, color) in steps() {
            let (fill, edge) = on_bar(color);
            for ground in [theme::surface(), theme::surface().blend(theme::hover())] {
                for shown in [fill, edge] {
                    let found = theme::contrast(shown, ground);
                    assert!(found >= theme::FOR_ICONS, "{shown:?} on {ground:?}: {found}");
                }
            }
        }
    }

    #[test]
    fn a_narrow_line_loses_words_then_names_and_then_there_are_more_lines() {
        let width = |room: Room, _| 40.0 + if room.names { 30.0 } else { 0.0 } + if room.more { 50.0 } else { 0.0 };
        let kept = |parts, whole: f32, last: f32| {
            let plan = plan(parts, [whole, last], width);
            (plan.room.more, plan.room.names, plan.columns.len(), plan.lines)
        };
        assert_eq!(kept(4, 600.0, 528.0), (true, true, 4, 1));
        assert_eq!(kept(4, 600.0, 527.0), (false, true, 4, 1));
        assert_eq!(kept(4, 300.0, 208.0), (false, false, 4, 1));
        assert_eq!(kept(4, 240.0, 200.0), (true, false, 2, 2));
        assert_eq!(kept(5, 160.0, 100.0), (false, false, 3, 2));
        // Three of six would not fit beside the buttons, so nothing is there.
        assert_eq!(kept(6, 160.0, 90.0), (false, false, 3, 3));
        assert_eq!(kept(4, 160.0, 90.0), (false, false, 3, 2));
        assert_eq!(kept(3, 40.0, 40.0), (false, false, 1, 3));
        assert_eq!(kept(0, 10.0, 10.0).3, 1);
        // A wide part only makes its own column wide.
        let uneven = plan(5, [220.0, 150.0], |_, part| if part == 1 { 100.0 } else { 30.0 });
        assert_eq!(uneven.columns, [30.0 + BETWEEN, 100.0 + BETWEEN, 30.0 + BETWEEN]);
    }

    #[test]
    fn the_person_chooses_what_stands_there() {
        let (mut app, _wire) = crate::app::fake::window();
        let host = json!({ "availableMemoryBytes": 0, "totalMemoryBytes": 16_u64 << 30, "cpuUtilization": 0.5 });
        app.host = Host::after(&Host::default(), &host);
        let ids = |app: &App| app.stats().iter().map(|meter| (meter.id, meter.number.clone())).collect::<Vec<_>>();
        let part = |id, number: &str| (id, number.to_owned());
        assert_eq!(ids(&app), [part("ram", "16.0"), part("cpu", "50%")]);
        let windows = json!([{ "id": "five_hour", "kind": "session", "label": "Session", "usedPercent": 34 },
            { "id": "seven_day", "kind": "weekly", "label": "Weekly", "usedPercent": 61 }]);
        let limits = json!({ "windows": windows });
        app.config.providers =
            vec![json!({ "instanceId": "other", "driver": "claudeAgent", "enabled": true, "usageLimits": limits })];
        assert_eq!(ids(&app)[..2], [part("five", "34%"), part("week", "61%")]);
        app.toggle_stat("ram");
        app.toggle_stat("cpu");
        app.toggle_stat("week");
        app.toggle_stat("agents");
        assert_eq!(ids(&app), [part("five", "34%"), part("agents", "0")]);
        assert!(app.cli_look(Some("stats"), Some("cost,nothing")).is_err());
        app.cli_look(Some("stats"), Some("tokens, cost")).unwrap();
        assert_eq!(ids(&app), [], "nothing was read yet");
        app.today.hear(&json!({ "buckets": [{ "costUsd": 1.5, "totals": { "outputTokens": 2_000 } }] }));
        assert_eq!(ids(&app), [part("cost", "$1.50"), part("tokens", "2K")]);
        app.cli_look(Some("stats"), Some("none")).unwrap();
        assert!(app.stored.look.stats.is_empty());
    }

    #[test]
    fn a_speed_has_at_most_one_digit_after_the_point() {
        let words = |bytes: f64| {
            let (number, unit) = speed(bytes);
            format!("{number} {unit}")
        };
        let speeds = [0.0, 30.0, 400.0, 9_940.0, 9_960.0, 340_400.0, 999_400.0, 999_600.0, 1_234_000.0, 99_960_000.0];
        let texts = ["0", "0", "0.4", "9.9", "10", "340", "999", "1.0", "1.2", "100"].map(str::to_owned);
        for (at, (bytes, text)) in speeds.into_iter().zip(texts).enumerate() {
            assert_eq!(words(bytes), format!("{text} {}", if at < 7 { "KB/s" } else { "MB/s" }));
        }
    }

    #[test]
    fn the_bar_of_the_network_grows_by_ten_times_as_much() {
        let bytes = [0.0, 10_000.0, 100_000.0, 1_000_000.0, 100_000_000.0, 1_000_000_000.0];
        for (bytes, share) in bytes.into_iter().zip([0.0, 0.0, 0.25, 0.5, 1.0, 1.0]) {
            assert!((traffic(bytes) - share).abs() < 1e-9, "{bytes}");
        }
    }

    #[test]
    fn a_part_without_a_number_is_left_out() {
        let names = |answer: Value| {
            let host = Host::after(&Host::default(), &answer);
            host.meters().iter().map(|meter| (meter.name, meter.more.clone())).collect::<Vec<_>>()
        };
        let part = |name, more: &str| (name, more.to_owned());
        assert_eq!(names(json!({})), []);
        // A server from before this change, on a computer or with a counter that says nothing.
        let mut answer = json!({ "availableMemoryBytes": 0, "totalMemoryBytes": 16_u64 << 30, "cpuUtilization": 0.5 });
        let old = [part("RAM", "of 16.0"), part("CPU", "")];
        assert_eq!(names(answer.clone()), old);
        answer["cpuMegahertz"] = json!(0);
        answer["network"] = Value::Null;
        answer["systemDisk"] = json!({ "drive": "C:", "utilization": null });
        assert_eq!(names(answer.clone()), old);
        answer["cpuMegahertz"] = json!(2_840);
        answer["gpuUtilization"] = json!(0);
        answer["network"] = json!({ "kind": "lan", "receivedBytesPerSecond": 5, "sentBytesPerSecond": 5 });
        answer["systemDisk"]["utilization"] = json!(0.03);
        let all = [old[0].clone(), part("CPU", "2.8 GHz"), part("GPU", ""), part("LAN", ""), part("Disk", "")];
        assert_eq!(names(answer.clone()), all);
        answer["network"] = json!({ "kind": "offline" });
        assert_eq!(names(answer)[3], part("Offline", ""));
    }
}
