//! Whether the computer has too much to do, which the app shows as a triangle below the threads.
//! The limits are those of `HostResources.ts`. As there, a full disk is seen on every system, and
//! work that waits for the processor, memory or a disk only where the system says so: here, Linux.

use crate::time;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const PAUSE: Duration = Duration::from_secs(5);
/// Nobody looked for so long that a problem may have ended and come back.
const GAP: Duration = Duration::from_secs(30);
const GIB: u64 = 1024 * 1024 * 1024;
/// A level ends only well below where it began, so that the triangle does not flicker.
const EXIT: f64 = 0.4;
const KINDS: [&str; 4] = ["memory", "disk", "cpu", "io"];

type Levels = [Level; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
enum Level {
    #[default]
    None,
    Elevated,
    Severe,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::None => "none",
            Level::Elevated => "elevated",
            Level::Severe => "severe",
        }
    }
}

fn grade(before: Level, value: Option<f64>, elevated: f64, severe: f64) -> Level {
    let holds = |level: Level, from: f64| {
        let from = if before >= level { from * EXIT } else { from };
        value.is_some_and(|value| value >= from)
    };
    if holds(Level::Severe, severe) {
        Level::Severe
    } else if holds(Level::Elevated, elevated) {
        Level::Elevated
    } else {
        Level::None
    }
}

fn of_disk(before: Level, (free, total): (u64, u64)) -> Level {
    let (free, total) = (free as f64, total as f64);
    let below =
        |level: Level, limit: f64| free < if before >= level { limit * 1.25 } else { limit };
    let gib = GIB as f64;
    if below(Level::Severe, (5.0 * gib).min(total * 0.05)) {
        Level::Severe
    } else if below(Level::Elevated, (20.0 * gib).min(total * 0.15)) {
        Level::Elevated
    } else {
        Level::None
    }
}

/// Waiting work is too much for the processor only while that is nearly always busy.
fn of_cpu(before: Level, waiting: Option<f64>, idle: Option<f64>) -> Level {
    let level = grade(before, waiting, 25.0, 60.0);
    let Some(idle) = idle else {
        return level;
    };
    let is_busy = |at: Level| idle < if before >= at { 0.1 / EXIT } else { 0.1 };
    if level == Level::Severe && is_busy(Level::Severe) {
        Level::Severe
    } else if level > Level::None && is_busy(Level::Elevated) {
        Level::Elevated
    } else {
        Level::None
    }
}

/// An average of Linux's own record of waiting work, in percent.
fn waited(kind: &str, who: &str, window: &str) -> Option<f64> {
    let text = std::fs::read_to_string(format!("/proc/pressure/{kind}")).ok()?;
    let line = text.lines().find(|line| line.starts_with(who))?;
    let value = line.split_whitespace().find_map(|word| {
        let (name, value) = word.split_once('=')?;
        (name == window).then_some(value)
    });
    value?.parse().ok()
}

/// How much of the memory a program could still get.
fn free_memory() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let of = |name: &str| {
        let line = text.lines().find(|line| line.starts_with(name))?;
        line.split_whitespace().nth(1)?.parse::<f64>().ok()
    };
    Some(of("MemAvailable:")? / of("MemTotal:")?)
}

/// The time of all processors so far: without work, and all of it.
fn processor_time() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    let parts = text.lines().next()?.split_whitespace().skip(1).take(8);
    let parts: Vec<u64> = parts.map(|part| part.parse().unwrap_or(0)).collect();
    Some((parts.get(3)? + parts.get(4)?, parts.iter().sum()))
}

/// The free and the whole space of the disk with the data or with the worktrees: the fuller one.
pub fn disk(data_dir: &Path) -> Option<(u64, u64)> {
    let worktrees = data_dir.parent().unwrap_or(data_dir).join("worktrees");
    let of = |folder: &Path| {
        // The folder for worktrees comes with the first one.
        let folder = folder.ancestors().find(|folder| folder.is_dir())?;
        Some((
            fs4::available_space(folder).ok()?,
            fs4::total_space(folder).ok()?,
        ))
    };
    let all = [data_dir, &worktrees].into_iter().filter_map(of);
    all.filter(|(_, total)| *total > 0)
        .min_by(|(free, total), (other, whole)| {
            let share = |free: u64, total: u64| free as f64 / total as f64;
            share(*free, *total).total_cmp(&share(*other, *whole))
        })
}

/// Coarse, so that ordinary work on the disk does not send something every time.
fn coarse(bytes: u64) -> u64 {
    if bytes == 0 {
        return 0;
    }
    let step = 1_u64 << bytes.ilog2().saturating_sub(3).max(20);
    bytes.div_ceil(step) * step
}

struct Meter {
    data_dir: PathBuf,
    levels: Levels,
    since: [Option<i64>; 4],
    processor: Option<(u64, u64)>,
    looked: Option<Instant>,
}

impl Meter {
    fn look(&mut self) -> Value {
        if self
            .looked
            .replace(Instant::now())
            .is_none_or(|at| at.elapsed() > GAP)
        {
            (self.since, self.processor) = ([None; 4], None);
        }
        let [memory, disk, cpu, io] = self.levels;
        // Others can wait for memory at a limit of their own, so this counts when little is left.
        let is_short = free_memory().is_none_or(|share| share < 0.1);
        let some = waited("memory", "some", "avg10").filter(|_| is_short);
        let full = waited("memory", "full", "avg10").filter(|_| is_short);
        let some = grade(memory, some, 10.0, f64::INFINITY);
        let full = grade(memory, full, 2.0, 10.0);
        let now = processor_time();
        let idle = self.processor.zip(now).and_then(|(before, now)| {
            let all = now.1.checked_sub(before.1).filter(|all| *all > 0)?;
            Some(now.0.saturating_sub(before.0) as f64 / all as f64)
        });
        self.processor = now;
        let space = self::disk(&self.data_dir);
        self.levels = [
            if full > some { full } else { some },
            space.map_or(Level::None, |space| of_disk(disk, space)),
            of_cpu(cpu, waited("cpu", "some", "avg60"), idle),
            grade(io, waited("io", "full", "avg60"), 10.0, 30.0),
        ];
        let mut out = json!({ "diskFreeBytes": null, "heaviestAgents": [], "severeSince": {} });
        for (at, kind) in KINDS.iter().enumerate() {
            let level = self.levels[at];
            out[kind] = level.name().into();
            if level == Level::Severe {
                let since = *self.since[at].get_or_insert_with(time::now_ms);
                out["severeSince"][kind] = since.into();
            } else {
                self.since[at] = None;
            }
        }
        if let (true, Some((free, _))) = (self.levels[1] > Level::None, space) {
            out["diskFreeBytes"] = coarse(free).into();
        }
        out
    }
}

/// The last look, as an event for the windows that asked for it.
pub struct Pressure(watch::Sender<Option<Arc<str>>>);

impl Pressure {
    /// Looks every few seconds, but only while a window wants to know.
    pub fn start(data_dir: &Path) -> Arc<Self> {
        let pressure = Arc::new(Self(watch::Sender::new(None)));
        let mut meter = Meter {
            data_dir: data_dir.to_owned(),
            levels: Levels::default(),
            since: [None; 4],
            processor: None,
            looked: None,
        };
        let shown = pressure.clone();
        tokio::spawn(async move {
            loop {
                if shown.0.receiver_count() > 0 {
                    let looked = tokio::task::spawn_blocking(move || (meter.look(), meter)).await;
                    let Ok((found, used)) = looked else { return };
                    meter = used;
                    let event = json!({
                        "version": 1, "type": "hostPressureUpdated", "payload": found,
                    });
                    let event: Arc<str> = event.to_string().into();
                    shown.0.send_if_modified(|last| {
                        let changed = last.as_ref() != Some(&event);
                        *last = Some(event);
                        changed
                    });
                }
                tokio::time::sleep(PAUSE).await;
            }
        });
        pressure
    }

    pub fn follow(&self) -> watch::Receiver<Option<Arc<str>>> {
        let mut heard = self.0.subscribe();
        heard.mark_changed();
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_ends_below_where_it_began() {
        let of = |before, value| grade(before, Some(value), 10.0, 30.0);
        assert_eq!(of(Level::None, 9.0), Level::None);
        assert_eq!(of(Level::Elevated, 9.0), Level::Elevated);
        assert_eq!(of(Level::Elevated, 3.0), Level::None);
        assert_eq!(of(Level::Severe, 13.0), Level::Severe);
        assert_eq!(grade(Level::Severe, None, 10.0, 30.0), Level::None);
        assert_eq!(of_cpu(Level::None, Some(80.0), Some(0.5)), Level::None);
        assert_eq!(of_cpu(Level::None, Some(80.0), Some(0.05)), Level::Severe);
    }

    #[test]
    fn a_disk_is_full_early_enough() {
        let of = |before, free, total| of_disk(before, (free * GIB, total * GIB));
        assert_eq!(of(Level::None, 100, 500), Level::None);
        assert_eq!(of(Level::None, 19, 500), Level::Elevated);
        assert_eq!(of(Level::None, 4, 500), Level::Severe);
        // A small one counts by its share.
        assert_eq!(of(Level::None, 6, 32), Level::None);
        assert_eq!(of(Level::Elevated, 24, 500), Level::Elevated);
        assert_eq!(coarse(4_800_000_000), 4_831_838_208);
    }
}
