//! Adds up requests by day or hour, model and folder. As `usageAggregation.ts`.

use super::prices::{self, Parts, Prices, Source};
use super::read::{Agent, Record, Speed, Totals};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const HOUR: f64 = 3_600_000.0;

/// Which requests count.
pub struct Window {
    zone: jiff::tz::TimeZone,
    since_day: String,
    until_day: String,
    hours: Option<(f64, f64)>,
}

impl Window {
    pub fn new(zone: &str, since: &str, until: &str, hours: Option<(f64, f64)>) -> Self {
        Self {
            zone: jiff::tz::TimeZone::get(zone).unwrap_or(jiff::tz::TimeZone::UTC),
            since_day: since.to_owned(),
            until_day: until.to_owned(),
            hours,
        }
    }

    fn day(&self, at: f64) -> Option<String> {
        let at = jiff::Timestamp::from_millisecond(at as i64).ok()?;
        Some(at.to_zoned_datetime(self.zone.clone()).date().to_string())
    }

    /// The day and the hour of a time, or `None` when it is outside.
    fn place(&self, at: f64) -> Option<(String, Option<i64>)> {
        if let Some((since, until)) = self.hours {
            let hour = ((at - since) / HOUR).floor() as i64;
            return (at >= since && at < until).then_some((self.day(at)?, Some(hour)));
        }
        let day = self.day(at)?;
        (day >= self.since_day && day <= self.until_day).then_some((day, None))
    }

    pub fn has(&self, at: f64) -> bool {
        self.place(at).is_some()
    }
}

/// Which models the person wants to see.
pub struct Filter<'a>(pub &'a Value);

impl Filter<'_> {
    fn keeps(&self, agent: Agent, model: &str) -> bool {
        let model = model.trim();
        let matches = |list: &Value| {
            list.as_array().into_iter().flatten().any(|one| {
                one["model"] == model
                    && (one["provider"].is_null() || one["provider"] == agent.name())
            })
        };
        (self.0["include"].is_null() || matches(&self.0["include"])) && !matches(&self.0["exclude"])
    }

    /// The same filter always in the same form, or `None` when it keeps everything.
    pub fn in_order(asked: &Value) -> Option<Value> {
        let sorted = |list: &Value| {
            let mut all: Vec<(String, Value)> = list
                .as_array()?
                .iter()
                .map(|one| {
                    (
                        json!([one["provider"], one["model"]]).to_string(),
                        one.clone(),
                    )
                })
                .collect();
            all.sort_by(|(one, _), (other, _)| one.cmp(other));
            all.dedup_by(|(one, _), (other, _)| one == other);
            Some(all.into_iter().map(|(_, one)| one).collect::<Vec<_>>())
        };
        let (include, exclude) = (sorted(&asked["include"]), sorted(&asked["exclude"]));
        let mut out = json!({});
        if let Some(include) = include {
            out["include"] = json!(include);
        }
        if let Some(exclude) = exclude.filter(|all| !all.is_empty()) {
            out["exclude"] = json!(exclude);
        }
        (out != json!({})).then_some(out)
    }
}

/// Other names that the person gave to models, each with the name at the end of the chain. Those
/// in a circle do not count.
pub fn names(settings: &Value) -> HashMap<String, Arc<str>> {
    let Some(names) = settings["usageModelAliases"].as_object() else {
        return HashMap::new();
    };
    let end = |start: &str| {
        let mut model = start;
        for _ in 0..=names.len() {
            match names.get(model).and_then(Value::as_str) {
                Some(next) => model = next,
                None => return Some(model.into()),
            }
        }
        None
    };
    names
        .keys()
        .filter_map(|name| Some((name.clone(), end(name)?)))
        .collect()
}

#[derive(Default)]
struct Sum {
    totals: Totals,
    dollars: f64,
    saved: f64,
    priced_cached: f64,
    parts: Option<Parts>,
    fast: f64,
    ultrafast: f64,
    premium: f64,
    records: u64,
    unpriced: u64,
    unpriced_tokens: f64,
    reported: u64,
    sessions: HashSet<Arc<str>>,
}

#[derive(PartialEq, Eq, Hash)]
struct Place {
    day: String,
    hour: Option<i64>,
    agent: &'static str,
    model: Arc<str>,
    folder: Arc<str>,
}

pub struct Adder<'a> {
    pub window: &'a Window,
    pub prices: &'a Prices,
    pub own: &'a Prices,
    pub names: &'a HashMap<String, Arc<str>>,
    pub filter: Filter<'a>,
    sums: IndexMap<Place, Sum>,
    /// Requests with a key, and where they count. Their copies come later and in other files.
    seen: IndexMap<Box<str>, (Record, Option<usize>)>,
}

impl<'a> Adder<'a> {
    pub fn new(
        window: &'a Window,
        prices: &'a Prices,
        own: &'a Prices,
        names: &'a HashMap<String, Arc<str>>,
        filter: &'a Value,
    ) -> Self {
        Self {
            window,
            prices,
            own,
            names,
            filter: Filter(filter),
            sums: IndexMap::new(),
            seen: IndexMap::new(),
        }
    }

    /// Whether the request counts here, and is not a copy.
    pub fn add(&mut self, agent: Agent, record: &Record, folder: &Arc<str>) -> bool {
        if !self.filter.keeps(agent, &record.model) {
            return false;
        }
        let mut record = record.clone();
        if let Some(name) = self.names.get(&*record.model) {
            record.model = name.clone();
            record.rate_model = None;
        }
        if let Some(key) = &record.key
            && let Some((held, place)) = self.seen.get_mut(key)
        {
            if place.is_some() {
                held.merge(&record);
            }
            return false;
        }
        let place = self.window.place(record.at).map(|(day, hour)| {
            let entry = self.sums.entry(Place {
                day,
                hour,
                agent: agent.name(),
                model: record.model.clone(),
                folder: folder.clone(),
            });
            let at = entry.index();
            let sum = entry.or_default();
            if !record.session.is_empty() {
                sum.sessions.insert(record.session.clone());
            }
            at
        });
        if let Some(key) = record.key.clone() {
            self.seen.insert(key, (record, place));
        } else if let Some(at) = place {
            self.count(at, &record);
        }
        place.is_some()
    }

    fn count(&mut self, at: usize, record: &Record) {
        let cost = prices::cost(self.prices, self.own, record);
        let sum = &mut self.sums[at];
        let (all, more) = (&mut sum.totals, &record.totals);
        all.input += more.input;
        all.cached += more.cached;
        all.written += more.written;
        all.output += more.output;
        all.reasoning += more.reasoning;
        sum.dollars += cost.dollars;
        if let Some(parts) = cost.parts {
            let held = sum.parts.get_or_insert([0.0; 4]);
            for (held, part) in held.iter_mut().zip(parts) {
                *held += part;
            }
        }
        match record.speed {
            Speed::Standard => {}
            Speed::Fast => sum.fast += cost.dollars,
            Speed::Ultrafast => sum.ultrafast += cost.dollars,
        }
        sum.premium += cost.premium;
        if let Some(saved) = cost.saved {
            sum.saved += saved;
            sum.priced_cached += more.cached;
        }
        sum.records += 1;
        match cost.source {
            Source::Priced => {}
            Source::Reported => sum.reported += 1,
            Source::Unknown => {
                sum.unpriced += 1;
                sum.unpriced_tokens += more.all();
            }
        }
    }

    pub fn finish(mut self) -> Vec<Value> {
        for (record, place) in std::mem::take(&mut self.seen).into_values() {
            if let Some(at) = place {
                self.count(at, &record);
            }
        }
        let start = self.window.hours.map_or(0.0, |(since, _)| since);
        self.sums.sort_by(|one, _, other, _| {
            (&one.day, one.hour, one.agent)
                .cmp(&(&other.day, other.hour, other.agent))
                .then_with(|| by_name(&one.model).cmp(&by_name(&other.model)))
        });
        let buckets = self.sums.into_iter().map(|(place, sum)| {
            let mut out = json!({ "day": place.day });
            if let Some(hour) = place.hour {
                out["hourStart"] = json!(crate::time::iso((start + hour as f64 * HOUR) as i64));
            }
            out["provider"] = json!(place.agent);
            out["model"] = json!(&*place.model);
            if !place.folder.is_empty() {
                out["sourcePath"] = json!(&*place.folder);
            }
            out["totals"] = json!({
                "uncachedInputTokens": sum.totals.input as u64,
                "cachedInputTokens": sum.totals.cached as u64,
                "cacheCreationTokens": sum.totals.written as u64,
                "outputTokens": sum.totals.output as u64,
                "reasoningTokens": sum.totals.reasoning as u64,
            });
            out["costUsd"] = json!(sum.dollars);
            out["cacheSavingsUsd"] = json!(sum.saved);
            if sum.totals.cached > 0.0 {
                out["pricedCachedInputTokens"] = json!(sum.priced_cached as u64);
            }
            if let Some([input, cached, written, output]) = sum.parts.map(|all| all.map(rounded)) {
                out["categoryCostUsd"] = json!({
                    "input": input, "cacheRead": cached, "cacheWrite": written, "output": output,
                });
            }
            for (name, dollars) in [
                ("fastCostUsd", sum.fast),
                ("ultrafastCostUsd", sum.ultrafast),
                ("speedPremiumUsd", sum.premium),
            ] {
                if rounded(dollars) != 0.0 {
                    out[name] = json!(rounded(dollars));
                }
            }
            out["costSource"] = json!(if sum.unpriced == sum.records {
                "unpriced"
            } else if sum.reported == sum.records {
                "providerReported"
            } else {
                "modelPriced"
            });
            out["records"] = json!(sum.records);
            out["unpricedRecords"] = json!(sum.unpriced);
            out["unpricedTokens"] = json!(sum.unpriced_tokens as u64);
            out["sessions"] = json!(sum.sessions.len());
            out
        });
        buckets.collect()
    }
}

fn rounded(dollars: f64) -> f64 {
    (dollars * 1e6).round() / 1e6
}

/// The order of names in a list for people: signs, digits, letters, whatever their size.
fn by_name(name: &str) -> (Vec<(u8, char)>, &str) {
    const SIGNS: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    let letters = name.chars().map(|letter| match SIGNS.find(letter) {
        Some(at) => (at as u8, ' '),
        None if letter.is_numeric() => (100, letter),
        None => (101, letter.to_lowercase().next().unwrap_or(letter)),
    });
    (letters.collect(), name)
}
