//! How full and busy the computer is, for the bottom bar. A rate is what came between two answers, so nothing runs in between.

use serde_json::{Value, json};
use slop_factory_counters::Card;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A younger answer is given again, because a rate over a very short time jumps.
const YOUNG: Duration = Duration::from_secs(1);
/// After this long without a question the last reading says nothing about now.
const OLD: Duration = Duration::from_secs(10);

/// What is kept open between the answers.
struct Meter {
    system: sysinfo::System,
    #[cfg(windows)]
    counters: Option<slop_factory_counters::Query>,
    network: Option<Counted>,
    read: Option<Instant>,
    answer: Value,
}

/// The card in use and what it had counted at that time.
struct Counted {
    card: Card,
    at: Instant,
}

/// What only Windows says. A part without its counter is `None`.
#[derive(Default)]
struct Asked {
    /// How fast the processors are, where 1 is their base speed.
    speed: Option<f64>,
    gpu: Option<f64>,
    disk: Option<f64>,
}

/// The answer to `server.getHostResources`, without the space of the data folder. Takes a moment when nobody asked lately.
pub fn look() -> Value {
    static METER: Mutex<Option<Meter>> = Mutex::new(None);
    let mut meter = METER.lock().unwrap_or_else(PoisonError::into_inner);
    meter.get_or_insert_with(Meter::new).look()
}

impl Meter {
    fn new() -> Self {
        Self {
            system: sysinfo::System::new(),
            #[cfg(windows)]
            counters: slop_factory_counters::Query::open(&[
                r"\Processor Information(_Total)\% Processor Performance",
                r"\GPU Engine(*)\Utilization Percentage",
                r"\PhysicalDisk(*)\% Idle Time",
            ]),
            network: None,
            read: None,
            answer: Value::Null,
        }
    }

    fn look(&mut self) -> Value {
        let age = self.read.map(|at| at.elapsed());
        if age.is_some_and(|age| age < YOUNG) {
            return self.answer.clone();
        }
        if age.is_none_or(|age| age > OLD) {
            self.read_all();
            std::thread::sleep(
                sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(200)),
            );
        }
        let network = self.read_all();
        self.answer = self.answer_with(network);
        self.read = Some(Instant::now());
        self.answer.clone()
    }

    /// Gives what the network did since the last time.
    fn read_all(&mut self) -> Option<Value> {
        self.system.refresh_memory();
        // In one call: on Windows each call measures the use again, and right after another one that is always 100 percent.
        self.system.refresh_cpu_specifics(
            sysinfo::CpuRefreshKind::nothing()
                .with_cpu_usage()
                .with_frequency(),
        );
        #[cfg(windows)]
        if let Some(counters) = &mut self.counters {
            counters.read();
        }
        let Some(card) = in_use(cards()?) else {
            self.network = None;
            return Some(json!({ "kind": "offline" }));
        };
        let now = Counted {
            card,
            at: Instant::now(),
        };
        let rates = self
            .network
            .as_ref()
            .and_then(|before| rates(before, &now))
            .unzip();
        let kind = if now.card.is_wifi { "wifi" } else { "lan" };
        self.network = Some(now);
        Some(json!({
            "kind": kind,
            "receivedBytesPerSecond": rates.0,
            "sentBytesPerSecond": rates.1,
        }))
    }

    fn answer_with(&mut self, network: Option<Value>) -> Value {
        let system = &self.system;
        let cpus = system.cpus();
        let base = cpus.iter().map(|cpu| cpu.frequency() as f64).sum::<f64>() / cpus.len() as f64;
        let mut answer = json!({
            "sampledAt": crate::time::now_ms(),
            "cpuUtilization": f64::from(system.global_cpu_usage()) / 100.0,
            "cpuCount": cpus.len(),
            "availableMemoryBytes": system.available_memory(),
            "totalMemoryBytes": system.total_memory(),
        });
        let asked = self.asked();
        let mut add = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                answer[name] = value;
            }
        };
        let megahertz = base * asked.speed.unwrap_or(1.0);
        add(
            "cpuMegahertz",
            (megahertz > 0.0).then(|| megahertz.round().into()),
        );
        add("gpuUtilization", asked.gpu.map(Into::into));
        let disk = asked.disk.map(|share| {
            let drive = drive();
            let free = fs4::available_space(format!("{drive}\\")).ok();
            json!({ "drive": drive, "utilization": share, "freeBytes": free })
        });
        add("systemDisk", disk);
        add("network", network);
        answer
    }

    #[cfg(windows)]
    fn asked(&mut self) -> Asked {
        let Some(counters) = &mut self.counters else {
            return Asked::default();
        };
        let speed = counters.values(0).first().map(|(_, percent)| *percent);
        Asked {
            speed: speed
                .filter(|percent| *percent > 0.0)
                .map(|percent| percent / 100.0),
            gpu: busiest_engine(&counters.values(1)),
            disk: disk_use(&counters.values(2), &drive()),
        }
    }

    #[cfg(not(windows))]
    fn asked(&mut self) -> Asked {
        Asked::default()
    }
}

/// The drive of Windows, such as `C:`.
fn drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

/// The use of the busiest engine of all graphics cards, from 0 to 1. Each program has a line for each engine, such as
/// `pid_1234_luid_0x00000000_0x0000C2B7_phys_0_eng_0_engtype_3D`.
#[cfg_attr(not(windows), allow(dead_code))]
fn busiest_engine(lines: &[(String, f64)]) -> Option<f64> {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, percent) in lines {
        let engine = name
            .strip_prefix("pid_")
            .and_then(|rest| rest.split_once('_'));
        if let Some((_, engine)) = engine {
            *engines.entry(engine).or_default() += percent;
        }
    }
    let most = engines.into_values().reduce(f64::max)?;
    Some((most / 100.0).clamp(0.0, 1.0))
}

/// How long the disk with this drive was busy, from 0 to 1. A disk is called after its drives, such as `0 C: D:`.
#[cfg_attr(not(windows), allow(dead_code))]
fn disk_use(idle: &[(String, f64)], drive: &str) -> Option<f64> {
    let has_drive = |name: &str| {
        name.split_whitespace()
            .any(|part| part.eq_ignore_ascii_case(drive))
    };
    let (_, percent) = idle.iter().find(|(name, _)| has_drive(name))?;
    Some((1.0 - percent / 100.0).clamp(0.0, 1.0))
}

/// Wi-Fi goes before a cable. Of several cards, the one that did most.
fn in_use(cards: Vec<Card>) -> Option<Card> {
    cards
        .into_iter()
        .max_by_key(|card| (card.is_wifi, card.received))
}

/// Bytes received and sent per second. None for another card, or one that began to count again.
fn rates(before: &Counted, now: &Counted) -> Option<(f64, f64)> {
    let seconds = (now.at - before.at).as_secs_f64();
    if before.card.id != now.card.id || seconds <= 0.0 {
        return None;
    }
    let rate = |before: u64, now: u64| Some(now.checked_sub(before)? as f64 / seconds);
    Some((
        rate(before.card.received, now.card.received)?,
        rate(before.card.sent, now.card.sent)?,
    ))
}

#[cfg(windows)]
use slop_factory_counters::cards;

/// Linux says what a card is only by its name, so without a known one nothing is said.
#[cfg(not(windows))]
fn cards() -> Option<Vec<Card>> {
    let networks = sysinfo::Networks::new_with_refreshed_list();
    let card = |(name, data): (&String, &sysinfo::NetworkData)| {
        let is_wifi = name.starts_with("wl");
        let is_known = is_wifi || name.starts_with("en") || name.starts_with("eth");
        (is_known && !data.ip_networks().is_empty()).then(|| Card {
            id: name
                .bytes()
                .fold(0, |id: u64, byte| id.wrapping_mul(31) + u64::from(byte)),
            is_wifi,
            received: data.total_received(),
            sent: data.total_transmitted(),
        })
    };
    let cards: Vec<Card> = networks.iter().filter_map(card).collect();
    (!cards.is_empty()).then_some(cards)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_engine_counts_with_all_its_programs() {
        let line = |program: u32, card: u32, engine: &str, percent: f64| {
            let name =
                format!("pid_{program}_luid_0x00000000_0x0000{card:04X}_phys_0_eng_{engine}");
            (name, percent)
        };
        let mut lines = vec![
            line(10, 1, "0_engtype_3D", 20.0),
            line(11, 1, "0_engtype_3D", 15.0),
            line(10, 1, "1_engtype_Copy", 30.0),
            line(10, 2, "0_engtype_3D", 25.0),
        ];
        assert_eq!(busiest_engine(&lines), Some(0.35));
        lines.push(line(12, 2, "0_engtype_3D", 90.0));
        assert_eq!(busiest_engine(&lines), Some(1.0));
        assert_eq!(busiest_engine(&[]), None);
    }

    #[test]
    fn the_disk_with_the_system_drive_counts() {
        let idle = [("_Total", 50.0), ("1 E:", 0.0), ("0 C: D:", 97.0)];
        let idle = idle.map(|(name, percent)| (name.to_owned(), percent));
        assert!((disk_use(&idle, "c:").unwrap() - 0.03).abs() < 1e-9);
        assert_eq!(disk_use(&idle, "F:"), None);
    }

    #[test]
    fn a_rate_is_about_one_card_and_the_time_between() {
        let start = Instant::now();
        let at = |id, received, seconds| Counted {
            card: Card {
                id,
                is_wifi: true,
                received,
                sent: 100,
            },
            at: start + Duration::from_secs(seconds),
        };
        assert_eq!(
            rates(&at(1, 1_000, 0), &at(1, 5_000, 2)),
            Some((2_000.0, 0.0))
        );
        assert_eq!(
            rates(&at(1, 1_000, 0), &at(2, 5_000, 2)),
            None,
            "another card"
        );
        assert_eq!(
            rates(&at(1, 5_000, 0), &at(1, 10, 2)),
            None,
            "it began again"
        );
        let card = |is_wifi, received| Card {
            id: received,
            is_wifi,
            received,
            sent: 0,
        };
        let chosen = in_use(vec![card(false, 900), card(true, 5), card(true, 7)]);
        assert_eq!(chosen.unwrap().id, 7);
        assert!(in_use(Vec::new()).is_none());
    }

    #[test]
    fn a_young_answer_is_given_again() {
        let mut meter = Meter::new();
        let first = meter.look();
        assert!(first["totalMemoryBytes"].as_u64().unwrap() > 0);
        assert!(first["cpuUtilization"].is_number());
        assert_eq!(meter.look(), first);
        assert!(
            !cfg!(target_os = "linux") || first.get("gpuUtilization").is_none(),
            "a part without a counter is left out"
        );
    }
}
