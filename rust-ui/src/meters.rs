//! How full and busy the computer is, in the bottom bar: a few parts of one kind, each with a small upright bar.

use crate::app::App;
use crate::theme::{self, Icon, MUTED, TEXT, icons, rgb, tint, xs};
use eframe::egui::{self, Color32, Painter, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// From how many percent on a bar has its color, and one step further the next.
const STEPS: [(f64, Color32); 4] =
    [(0.0, theme::SUCCESS), (60.0, rgb(0xfdc700)), (80.0, rgb(0xff8904)), (90.0, theme::ERROR)];
/// A color goes back only so many points below its step, so that it does not flicker.
const BACK: f64 = 3.0;

const ICON: f32 = 15.0;
const BAR: egui::Vec2 = vec2(5.0, 16.0);
const INSIDE: f32 = 5.0;
const WORD: f32 = 3.4;
const BETWEEN: f32 = 16.0;

/// A share from 0 to 1, and which of the `STEPS` it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    share: f64,
    step: usize,
}

impl Load {
    fn after(before: Option<Load>, share: f64) -> Self {
        let share = share.clamp(0.0, 1.0);
        let percent = (share * 100.0).round();
        let reached = |back: f64| STEPS.iter().rposition(|(from, _)| percent > from - back).unwrap_or(0);
        // The percent is a whole number, so half a point less is the step itself.
        let step = before.map_or(0, |before| before.step).min(reached(BACK)).max(reached(0.5));
        Self { share, step }
    }

    fn color(self) -> Color32 {
        STEPS[self.step].1
    }

    fn is_full(self) -> bool {
        self.step + 1 == STEPS.len()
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
    icon: Icon,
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
    fn of(icon: Icon, name: &'static str, load: Load) -> Self {
        Self {
            icon,
            name,
            fill: Some(load.share),
            color: load.color(),
            edge: MUTED,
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

    /// Draws it from `left` on, and gives how wide it is. An invisible painter only measures.
    fn draw(&self, painter: &Painter, left: f32, line: f32, room: Room) -> f32 {
        let alarm = |quiet| if self.is_full { theme::ERROR_TEXT } else { quiet };
        let mut x = left;
        let middle = Icon::settled(painter, pos2(x + ICON / 2.0, line + 8.0), ICON);
        self.icon.draw(painter, middle, ICON, alarm(MUTED));
        x += ICON + INSIDE;
        let Some(fill) = self.fill else {
            let name = |color| xs(color).weight(500.0).at(painter, pos2(x, line), self.name);
            return if room.names { x + name(MUTED) - left } else { ICON };
        };
        if room.names {
            x += xs(TEXT).weight(500.0).at(painter, pos2(x, line), self.name) + INSIDE;
        }
        upright(painter, pos2(x, line), fill, self.color, self.edge);
        x += BAR.x + INSIDE;
        let strong = xs(alarm(TEXT)).weight(600.0);
        let quiet = xs(MUTED).weight(500.0);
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
fn on_bar(color: Color32, band: Color32) -> (Color32, Color32) {
    let lit = band.blend(theme::HOVER);
    let shown = |color| theme::readable(color, lit, theme::FOR_ICONS);
    (shown(color), shown(theme::mix(MUTED, 0.4, band)))
}

/// A bar that fills from below.
fn upright(painter: &Painter, at: egui::Pos2, share: f64, color: Color32, edge: Color32) {
    use egui::emath::GuiRounding as _;
    let track = Rect::from_min_size(at.round_to_pixels(painter.pixels_per_point()), BAR);
    let round = BAR.x / 2.0;
    painter.rect_filled(track, round, tint(MUTED, 0.25));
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
    parts: usize,
}

/// Leaves out, in this order, what stands behind the numbers, the names, and the last parts, until `width` is no more than
/// `most`. The first two parts always stay.
fn room_for(parts: usize, most: f32, width: impl Fn(Room) -> f32) -> Room {
    let first = [(true, true), (false, true), (false, false)].map(|(more, names)| Room { more, names, parts });
    let fewer = (parts.min(2)..parts).rev().map(|parts| Room { more: false, names: false, parts });
    let smallest = Room { more: false, names: false, parts: parts.min(2) };
    first.into_iter().chain(fewer).find(|room| width(*room) <= most).unwrap_or(smallest)
}

impl Host {
    fn meters(&self) -> Vec<Meter> {
        let ram = self.ram.map(|load| {
            let (used, total) = (gigabytes(self.total - self.free), gigabytes(self.total));
            let about = format!("RAM: {used} of {total} GB in use");
            let more = format!("of {total} GB");
            Meter {
                number_usual: widest(&total),
                number_room: widest(&total),
                number: used,
                more_room: more.clone(),
                more,
                about,
                ..Meter::of(icons::MEMORY_STICK, "RAM", load)
            }
        });
        let cpu = self.cpu.map(|load| {
            let meter = Meter::of(icons::CPU, "CPU", load);
            let Some(speed) = self.megahertz.map(|speed| format!("{:.1} GHz", speed / 1_000.0)) else { return meter };
            let about = format!("{}, at {speed}", meter.about);
            Meter { more_room: widest(&speed), more: speed, about, ..meter }
        });
        let gpu = self.gpu.map(|load| Meter::of(icons::GPU, "GPU", load));
        let disk = self.disk.map(|load| {
            let free = self.drive.as_ref();
            let free = free.map(|(drive, free)| format!("\n{} GB free on {drive}", gigabytes(*free)));
            let about = format!("Disk: {} busy{}", load.percent(), free.unwrap_or_default());
            Meter { about, ..Meter::of(icons::HARD_DRIVE, "Disk", load) }
        });
        let network = self.network.as_ref().map(Network::meter);
        [ram, cpu, gpu, network, disk].into_iter().flatten().collect()
    }
}

impl Network {
    fn meter(&self) -> Meter {
        // Much traffic is not a problem, so this one is always green.
        let quiet = Meter::of(icons::WIFI, "Wi-Fi", Load::default());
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
    /// Draws the parts at the left end of the bottom bar, and gives where they end. All of them are one button for the list of
    /// what uses the memory.
    pub fn meters(&mut self, ui: &mut Ui, left: f32, line: f32, most_right: f32) -> f32 {
        let mut meters = self.host.meters();
        if meters.is_empty() {
            return left;
        }
        let band = self.shades().band;
        for meter in &mut meters {
            (meter.color, meter.edge) = on_bar(meter.color, band);
        }
        let painter = &ui.painter().clone();
        let mut unseen = painter.clone();
        unseen.set_invisible();
        let wide = |room: Room| {
            let parts = meters[..room.parts].iter().map(|meter| meter.draw(&unseen, 0.0, line, room));
            parts.sum::<f32>() + BETWEEN * (room.parts - 1) as f32
        };
        let first = left + 8.0;
        let room = room_for(meters.len(), most_right - 8.0 - first, wide);
        let behind = painter.add(egui::Shape::Noop);
        let mut x = first;
        let mut places = Vec::new();
        for meter in &meters[..room.parts] {
            let wide = meter.draw(painter, x, line, room);
            let place = Rect::from_min_size(pos2(x, line - 5.0), vec2(wide, 26.0));
            places.push((place.expand2(vec2(BETWEEN / 2.0, 0.0)), meter));
            x += wide + BETWEEN;
        }
        let end = x - BETWEEN + 8.0;
        let button = Rect::from_min_max(pos2(left, line - 5.0), pos2(end, line + 21.0));
        let response = ui.interact(button, ui.scope_id().with("memory"), Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "What uses the memory"));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        // Each part has a hint of its own, right above it.
        for (place, meter) in places.iter().filter(|_| !self.memory.is_open()) {
            let id = ui.scope_id().with(("meter", meter.icon.0));
            ui.interact(*place, id, Sense::hover()).on_hover_text(&meter.about);
        }
        self.memory_menu(&response);
        if response.hovered() || self.memory.is_open() {
            painter.set(behind, egui::Shape::rect_filled(button, 8.0, theme::HOVER));
        }
        end
    }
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
    fn every_bar_and_its_track_stand_out_on_every_project() {
        use crate::bar::Shades;
        let projects = theme::PROJECT_COLORS.map(|(name, color, _)| (name, Shades::of(color).band));
        for (name, band) in projects.into_iter().chain([("Home", Shades::GRAY.band)]) {
            for (_, color) in STEPS {
                let (fill, edge) = on_bar(color, band);
                for ground in [band, band.blend(theme::HOVER)] {
                    for shown in [fill, edge] {
                        let found = theme::contrast(shown, ground);
                        assert!(found >= theme::FOR_ICONS, "{name}: {shown:?} on {ground:?}: {found}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_narrow_bar_loses_words_then_names_then_the_last_parts() {
        let width = |room: Room| {
            room.parts as f32 * (40.0 + if room.names { 30.0 } else { 0.0 } + if room.more { 50.0 } else { 0.0 })
        };
        let kept = |most: f32| {
            let room = room_for(5, most, width);
            (room.more, room.names, room.parts)
        };
        assert_eq!(kept(600.0), (true, true, 5));
        assert_eq!(kept(599.0), (false, true, 5));
        assert_eq!(kept(349.0), (false, false, 5));
        assert_eq!(kept(199.0), (false, false, 4));
        assert_eq!(kept(159.0), (false, false, 3));
        assert_eq!(kept(119.0), (false, false, 2));
        assert_eq!(kept(-10.0), (false, false, 2));
        assert_eq!(room_for(1, 0.0, width).parts, 1);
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
        let old = [part("RAM", "of 16.0 GB"), part("CPU", "")];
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
