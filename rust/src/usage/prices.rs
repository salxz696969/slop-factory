//! What a request costs, from the public price list of LiteLLM. As `usagePricing.ts`.

use super::read::{Record, Speed, Totals};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

pub const LIST: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
const OTHER_LIST: &str = "https://api.github.com/repos/BerriAI/litellm/contents/model_prices_and_context_window.json?ref=main";

/// Dollars for one token.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rates {
    input: f64,
    output: f64,
    /// `None` when the list does not say it. Then the price of input counts, and nothing is known
    /// about what was saved.
    cached: Option<f64>,
    written: f64,
    written_1h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BySpeed {
    standard: Rates,
    fast: Option<Rates>,
    ultrafast: Option<Rates>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    usual: BySpeed,
    /// Other prices for long requests, the longest first.
    long: Vec<(f64, BySpeed)>,
}

pub type Prices = HashMap<String, Price>;

fn number(entry: &Map<String, Value>, name: &str) -> Option<f64> {
    entry.get(name)?.as_f64().filter(|value| value.is_finite())
}

impl Rates {
    fn read(
        entry: &Map<String, Value>,
        suffix: &str,
        standard: Option<&Self>,
        usual_output: Option<f64>,
    ) -> Option<Self> {
        let get = |name: &str| number(entry, &format!("{name}{suffix}"));
        let input = get("input_cost_per_token")?;
        let output = get("output_cost_per_token").or(usual_output)?;
        // In the same proportion to input as in the standard price.
        let standard = standard.filter(|standard| standard.input > 0.0);
        let like = |of: fn(&Self) -> f64| standard.map(|rates| of(rates) / rates.input * input);
        let written = get("cache_creation_input_token_cost")
            .or_else(|| like(|rates| rates.written))
            .unwrap_or(input);
        Some(Self {
            input,
            output,
            cached: get("cache_read_input_token_cost").or_else(|| {
                let standard = standard?;
                Some(standard.cached? / standard.input * input)
            }),
            written,
            written_1h: get("cache_creation_input_token_cost_above_1hr")
                .or_else(|| like(|rates| rates.written_1h))
                .unwrap_or(written),
        })
    }

    fn times(self, by: f64) -> Self {
        Self {
            input: self.input * by,
            output: self.output * by,
            cached: self.cached.map(|cached| cached * by),
            written: self.written * by,
            written_1h: self.written_1h * by,
        }
    }

    /// The same price from two sellers, or `None` when they differ.
    fn with(self, other: Self) -> Option<Self> {
        let cached = |rates: Self| rates.cached.unwrap_or(rates.input);
        let plain = |rates: Self| Self {
            cached: Some(cached(rates)),
            ..rates
        };
        (plain(self) == plain(other)).then(|| Self {
            cached: self.cached.and(other.cached),
            ..self
        })
    }
}

impl BySpeed {
    fn read(entry: &Map<String, Value>, standard: Rates, suffix: &str) -> Self {
        let times = entry
            .get("provider_specific_entry")
            .and_then(|own| own["fast"].as_f64())
            .filter(|times| *times > 0.0);
        let named =
            |speed: &str| Rates::read(entry, &format!("{suffix}_{speed}"), Some(&standard), None);
        Self {
            standard,
            fast: times.map_or_else(|| named("priority"), |times| Some(standard.times(times))),
            ultrafast: named("ultrafast"),
        }
    }

    fn with(self, other: Self) -> Option<Self> {
        let both = |one: Option<Rates>, other: Option<Rates>| match (one, other) {
            (Some(one), Some(other)) => one.with(other).map(Some),
            (one, other) => Some(one.or(other)),
        };
        Some(Self {
            standard: self.standard.with(other.standard)?,
            fast: both(self.fast, other.fast)?,
            ultrafast: both(self.ultrafast, other.ultrafast)?,
        })
    }

    fn at(&self, speed: Speed) -> Option<Rates> {
        match speed {
            Speed::Standard => Some(self.standard),
            Speed::Fast => self.fast,
            Speed::Ultrafast => self.ultrafast,
        }
    }
}

impl Price {
    fn read(entry: &Map<String, Value>) -> Option<Self> {
        let standard = Rates::read(entry, "", None, None)?;
        let mut limits: Vec<u32> = entry.keys().filter_map(|name| limit_in(name)).collect();
        limits.sort_unstable_by(|a, b| b.cmp(a));
        limits.dedup();
        let long = limits.into_iter().map(|limit| {
            let suffix = format!("_above_{limit}k_tokens");
            let own = Rates::read(entry, &suffix, Some(&standard), Some(standard.output));
            let rates = BySpeed::read(entry, own.unwrap_or(standard), &suffix);
            (f64::from(limit) * 1000.0, rates)
        });
        Some(Self {
            usual: BySpeed::read(entry, standard, ""),
            long: long.collect(),
        })
    }

    fn with(&self, other: &Self) -> Option<Self> {
        let usual = self.usual.with(other.usual)?;
        let long = match (self.long.as_slice(), other.long.as_slice()) {
            ([], long) | (long, []) => long.to_vec(),
            (one, other) if one.len() == other.len() => one
                .iter()
                .zip(other)
                .map(|((limit, one), (same, other))| {
                    Some((*limit, one.with(*other).filter(|_| limit == same)?))
                })
                .collect::<Option<_>>()?,
            _ => return None,
        };
        Some(Self { usual, long })
    }

    /// A price that the person set themselves, in dollars for a million tokens.
    fn own(prices: &Value) -> Option<Self> {
        let get = |name: &str| Some(prices[name].as_f64()? / 1_000_000.0);
        let input = get("inputCostPerMillionTokens")?;
        let written = get("cacheWriteCostPerMillionTokens").unwrap_or(input);
        let standard = Rates {
            input,
            output: get("outputCostPerMillionTokens")?,
            cached: Some(get("cacheReadCostPerMillionTokens").unwrap_or(input)),
            written,
            written_1h: written,
        };
        Some(Self {
            usual: BySpeed {
                standard,
                fast: None,
                ultrafast: None,
            },
            long: Vec::new(),
        })
    }

    fn at(&self, speed: Speed, record: &Record) -> Rates {
        // The limit is for one request, and some records are of several.
        let asked = record.totals.input + record.totals.cached + record.totals.written;
        let asked = asked / record.calls.max(1.0);
        let long = self.long.iter().find(|(limit, _)| asked > *limit);
        let long = long.map(|(_, rates)| rates);
        long.and_then(|rates| rates.at(speed))
            .or_else(|| self.usual.at(speed))
            .or(long.map(|rates| rates.standard))
            .unwrap_or(self.usual.standard)
    }
}

/// 200 in `input_cost_per_token_above_200k_tokens_priority`.
fn limit_in(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("input_cost_per_token_above_")?;
    let (limit, rest) = rest.split_once("k_tokens")?;
    let known = matches!(rest, "" | "_priority" | "_ultrafast") && limit.len() <= 7;
    limit.parse().ok().filter(|_| known)
}

/// The makers of models. Their own price counts before that of somebody who sells them on.
const MAKERS: [&str; 10] = [
    "anthropic",
    "deepseek",
    "gemini",
    "meta",
    "minimax",
    "mistral",
    "moonshot",
    "openai",
    "xai",
    "zai",
];

fn is_maker(name: &str) -> bool {
    name.split_once('/')
        .is_some_and(|(seller, _)| MAKERS.contains(&seller))
}

fn bare(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, bare)| bare)
}

fn plain(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn read(list: &Value) -> Prices {
    let mut prices = Prices::new();
    let mut other_names = BTreeMap::new();
    for (name, entry) in list.as_object().into_iter().flatten() {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let name = plain(name);
        if name.is_empty() {
            continue;
        }
        if let Some(price) = Price::read(entry) {
            prices.insert(name, price);
        } else if let Some(other) = entry.get("alias_of").and_then(Value::as_str) {
            other_names.insert(name, plain(other));
        }
    }
    let resold = add_bare(&mut prices);
    let corrected = correct(&prices, &other_names, &resold);
    prices.extend(corrected);
    let more: Vec<_> = other_names
        .keys()
        .filter(|name| !prices.contains_key(*name))
        .filter_map(|name| {
            let end = end_of(&prices, &other_names, name)?;
            Some((name.clone(), prices[end].clone()))
        })
        .collect();
    prices.extend(more);
    add_bare(&mut prices);
    prices
}

/// Follows other names to one that has a price.
fn end_of<'a>(
    prices: &Prices,
    others: &'a BTreeMap<String, String>,
    name: &str,
) -> Option<&'a String> {
    let mut next = others.get(name);
    for _ in 0..=others.len() {
        let name = next?;
        if prices.contains_key(name) {
            return Some(name);
        }
        next = others.get(name);
    }
    None
}

/// Names without the seller, where the sellers agree. Gives back those that no maker sells.
fn add_bare(prices: &mut Prices) -> HashSet<String> {
    let mut found: HashMap<String, (Option<Price>, bool)> = HashMap::new();
    for (name, price) in &*prices {
        let short = if name.contains('/') {
            bare(name)
        } else {
            name.strip_prefix("anthropic.").unwrap_or(name)
        };
        if short.is_empty() || short == name || prices.contains_key(short) {
            continue;
        }
        let maker = is_maker(name);
        match found.get_mut(short) {
            Some(held) if !maker || held.1 => {
                if held.1 == maker {
                    held.0 = held.0.as_ref().and_then(|held| held.with(price));
                }
            }
            _ => {
                found.insert(short.to_owned(), (Some(price.clone()), maker));
            }
        }
    }
    let mut resold = HashSet::new();
    for (name, (price, maker)) in found {
        let Some(price) = price else { continue };
        if !maker {
            resold.insert(name.clone());
        }
        prices.insert(name, price);
    }
    resold
}

/// Where a maker says that a name is another name of a model, that price counts and not the one of
/// somebody who sells it. Names that point at each other in a circle keep theirs.
fn correct(prices: &Prices, others: &BTreeMap<String, String>, resold: &HashSet<String>) -> Prices {
    let mut targets: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for name in others.keys() {
        let short = bare(name);
        if prices.contains_key(name) || !is_maker(name) || !resold.contains(short) {
            continue;
        }
        if let Some(end) = end_of(prices, others, name) {
            let held = targets.entry(short).or_default();
            if !held.contains(&end.as_str()) {
                held.push(end);
            }
        }
    }
    let circular = |start: &str| {
        let mut seen = HashSet::new();
        let mut waiting = vec![start];
        while let Some(name) = waiting.pop() {
            for target in targets.get(name).into_iter().flatten() {
                if *target == start {
                    return true;
                }
                if seen.insert(*target) {
                    waiting.push(target);
                }
            }
        }
        false
    };
    let mut done: Prices = targets
        .keys()
        .filter(|name| circular(name))
        .map(|name| ((*name).to_owned(), prices[*name].clone()))
        .collect();
    fn settle(
        name: &str,
        prices: &Prices,
        targets: &BTreeMap<&str, Vec<&str>>,
        done: &mut Prices,
    ) -> Price {
        if let Some(price) = done.get(name) {
            return price.clone();
        }
        let Some(all) = targets.get(name) else {
            return prices[name].clone();
        };
        let mut all = all.iter();
        let mut merged = all.next().map(|name| settle(name, prices, targets, done));
        for target in all {
            let price = settle(target, prices, targets, done);
            merged = merged.and_then(|merged| merged.with(&price));
        }
        let price = merged.unwrap_or_else(|| prices[name].clone());
        done.insert(name.to_owned(), price.clone());
        price
    }
    for name in targets.keys() {
        settle(name, prices, &targets, &mut done);
    }
    done
}

/// Never sold, or a family of models with several prices.
const WITHOUT_PRICE: [&str; 6] = [
    "<synthetic>",
    "synthetic",
    "opus",
    "sonnet",
    "haiku",
    "fable",
];

fn key(model: &str) -> Option<String> {
    let mut name = plain(model);
    if let Some(at) = name.find('[') {
        name.truncate(at);
    }
    let short = bare(&name);
    (!short.is_empty() && !WITHOUT_PRICE.contains(&short)).then_some(name)
}

pub fn price_of<'a>(prices: &'a Prices, model: &str) -> Option<&'a Price> {
    prices.get(&key(model)?)
}

/// A model that a newer list may have.
pub fn is_unlisted(prices: &Prices, model: &str) -> bool {
    key(model).is_some_and(|key| !prices.contains_key(&key))
}

pub fn own(settings: &Value) -> Prices {
    let own = settings["usagePriceOverrides"].as_object();
    own.into_iter()
        .flatten()
        .filter_map(|(model, prices)| Some((model.trim().to_owned(), Price::own(prices)?)))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Reported,
    Priced,
    Unknown,
}

/// Input, cached input, cache writes, output.
pub type Parts = [f64; 4];

#[derive(Debug)]
pub struct Cost {
    pub dollars: f64,
    pub source: Source,
    pub parts: Option<Parts>,
    /// What the faster answer cost more.
    pub premium: f64,
    pub saved: Option<f64>,
}

fn parts(record: &Record, rates: &Rates) -> Parts {
    let Totals {
        input,
        cached,
        written,
        output,
        ..
    } = record.totals;
    let hour = record.written_1h.min(written);
    [
        input * rates.input,
        cached * rates.cached.unwrap_or(rates.input),
        (written - hour) * rates.written + hour * rates.written_1h,
        output * rates.output,
    ]
}

pub fn cost(prices: &Prices, own: &Prices, record: &Record) -> Cost {
    let own = own.get(record.model.trim());
    let reported = record
        .reported
        .filter(|cost| own.is_none() && *cost >= 0.0 && cost.is_finite());
    let whole = |saved| Cost {
        dollars: reported.unwrap_or(0.0),
        source: reported.map_or(Source::Unknown, |_| Source::Reported),
        parts: None,
        premium: 0.0,
        saved,
    };
    let listed = || {
        let named = record.rate_model.as_deref();
        named
            .and_then(|model| price_of(prices, model))
            .or_else(|| price_of(prices, &record.model))
    };
    let Some(price) = own.or_else(listed) else {
        return whole(None);
    };
    let rates = price.at(record.speed, record);
    let saved = rates
        .cached
        .map(|cached| record.totals.cached * (rates.input - cached));
    let list = parts(record, &rates);
    let sum: f64 = list.iter().sum();
    if reported.is_some() && sum <= 0.0 {
        return whole(saved);
    }
    let premium = if record.speed == Speed::Standard {
        0.0
    } else {
        let standard = parts(record, &price.at(Speed::Standard, record));
        sum - standard.iter().sum::<f64>()
    };
    let scale = reported.map_or(1.0, |reported| reported / sum);
    Cost {
        dollars: reported.unwrap_or(sum),
        source: reported.map_or(Source::Priced, |_| Source::Reported),
        parts: Some(list.map(|part| part * scale)),
        premium: premium * scale,
        saved,
    }
}

/// Asks for the newest list. Nothing about the person or what they used goes out.
pub fn fetch() -> Option<(Value, Prices)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let ask = |address: &str, accept: &str| {
        let mut answer = agent.get(address).header("accept", accept).call().ok()?;
        let body = answer.body_mut().with_config().limit(64 * 1024 * 1024);
        let list: Value = body.read_json().ok()?;
        let prices = read(&list);
        (!prices.is_empty()).then_some((list, prices))
    };
    ask(LIST, "application/json").or_else(|| ask(OTHER_LIST, "application/vnd.github.raw+json"))
}
