//! Search in the messages of all threads. SQLite's index, which the triggers of the database keep,
//! gives the messages that hold the words. This file decides how well each one fits and which
//! thread comes first, with the numbers of `ThreadSearch.ts` and `paletteSearch.ts`.

use crate::db::Failure;
use crate::time;
use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// The newest messages with the words that are read, and how many of them may pass the filters.
const CANDIDATES: usize = 10_000;
const HITS: usize = 2_000;
/// Without a word that the index can look up, only the newest messages are read.
const SCANNED: usize = 20_000;

/// At the start of a word, and inside one.
const PREFIX: f64 = 0.8;
const INSIDE: f64 = 0.3;
const TOGETHER: f64 = 0.25;
const NEAR: f64 = 0.1;
/// About what one row of the results shows.
const NEAR_LETTERS: usize = 60;
/// The most white space between two words that are searched in double quotes.
const GAP: usize = 16;
/// Accents that the index may hold as signs of their own.
const WORD_ACCENTS: usize = 3;

const SNIPPET: usize = 240;
const SNIPPET_LEAD: usize = 24;

const DAY: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const HALF_LIFE: f64 = 14.0 * DAY;
const PICK_LASTS: f64 = 21.0 * DAY;
const PICK_LETTERS: usize = 32;

fn is_cjk(letter: char) -> bool {
    matches!(u32::from(letter), 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
}

/// A letter that the index for two letters holds.
fn is_paired(letter: char) -> bool {
    matches!(u32::from(letter),
        0x3041..=0x3096 | 0x309d..=0x309f | 0x30a1..=0x30fa | 0x30fc..=0x30ff | 0x3400..=0x4dbf
        | 0x4e00..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff)
}

pub fn folded(text: &str) -> String {
    text.chars().map(fold).collect()
}

/// Without case and accents. One that would become several letters stays, so places stay the same.
fn fold(letter: char) -> char {
    if letter.is_ascii() {
        return letter.to_ascii_lowercase();
    }
    let mut plain = std::iter::once(letter)
        .nfkd()
        .filter(|part| !is_combining_mark(*part))
        .flat_map(char::to_lowercase);
    let mut lower = letter.to_lowercase();
    let folded = match (plain.next(), plain.next()) {
        (Some(one), None) => one,
        _ => match (lower.next(), lower.next()) {
            (Some(one), None) => one,
            _ => letter,
        },
    };
    match folded {
        'ς' => 'σ',
        '‘' | '’' => '\'',
        'ł' => 'l',
        'ø' => 'o',
        'đ' | 'ð' => 'd',
        'ħ' => 'h',
        'ı' => 'i',
        other => other,
    }
}

struct Query {
    /// All words in the order typed.
    words: Vec<String>,
    /// Three letters, or two in scripts where that is a common word. All must be there.
    long: Vec<String>,
    /// They only narrow what the long ones find.
    short: Vec<String>,
    /// In double quotes: only the words together count.
    exact: bool,
}

impl Query {
    fn new(text: &str) -> Self {
        let is_quote = |letter| matches!(letter, '"' | '“' | '”');
        let trimmed = text.trim();
        let exact = trimmed.chars().count() > 2
            && trimmed.starts_with(is_quote)
            && trimmed.ends_with(is_quote);
        let around = |letter: char| "\"'`“”‘’".contains(letter) || letter.is_whitespace();
        let words: Vec<String> = text
            .trim_matches(around)
            .replace(['‘', '’'], "'")
            .nfc()
            .collect::<String>()
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let searchable = |word: &&String| {
            let letters = word.chars().count();
            let pair = |letter| is_cjk(letter) || matches!(letter, '\u{ac00}'..='\u{d7af}');
            letters >= 3 || (letters == 2 && word.chars().any(pair))
        };
        let (long, short) = words.iter().cloned().partition(|word| searchable(&word));
        Query {
            words,
            long,
            short,
            exact,
        }
    }

    /// The table to look in and what to look for, or nothing when neither index can serve it.
    fn lookup(&self) -> Option<(&'static str, String)> {
        let quoted = |words: &[String]| {
            let words = words
                .iter()
                .map(|word| format!("\"{}\"", word.replace('"', "\"\"")));
            words.collect::<Vec<_>>().join(" ")
        };
        if self.long.iter().all(|word| word.chars().count() >= 3) {
            let words = quoted(&self.long);
            let found = if self.exact && self.long.len() > 1 {
                let letters = self.words.join(" ").chars().count();
                let gaps = (self.words.len() - 1) * (GAP + WORD_ACCENTS);
                format!("NEAR({words}, {})", letters + gaps)
            } else {
                words
            };
            return Some(("orchestration_v2_message_search", found));
        }
        let mut pairs = Vec::new();
        for word in &self.long {
            let letters: Vec<char> = word.chars().collect();
            if letters.len() > 1 && letters.iter().copied().all(is_paired) {
                pairs.extend(letters.windows(2).map(|pair| pair.iter().collect()));
            }
        }
        (!pairs.is_empty()).then(|| ("orchestration_v2_message_cjk_search", quoted(&pairs)))
    }

    /// As a choice in the results is stored: folded, and only the start of a long one.
    fn picked(&self) -> String {
        let words = self.words.join(" ");
        let start: String = words.chars().map(fold).take(PICK_LETTERS).collect();
        start.trim().to_owned()
    }
}

/// A text as letters, and the same letters folded.
struct Text {
    letters: Vec<char>,
    folded: Vec<char>,
}

impl Text {
    fn new(text: &str) -> Self {
        let letters: Vec<char> = text.nfc().collect();
        let folded = letters.iter().copied().map(fold).collect();
        Text { letters, folded }
    }

    fn at(&self, place: usize) -> Option<char> {
        self.letters.get(place).copied()
    }

    /// A word also starts where the case changes, as in `codeWord`, and at a number.
    fn starts_word(&self, place: usize) -> bool {
        let Some(letter) = self.at(place).filter(|letter| letter.is_alphanumeric()) else {
            // A word that begins with a sign, such as `.ts`, brings its own start.
            return true;
        };
        let before = |steps: usize| place.checked_sub(steps).and_then(|place| self.at(place));
        let Some(previous) = before(1) else {
            return true;
        };
        if matches!(previous, '\'' | '’') && before(2).is_some_and(char::is_alphanumeric) {
            return false;
        }
        let next_is_lower = self.at(place + 1).is_some_and(char::is_lowercase);
        !previous.is_alphanumeric()
            || (previous.is_lowercase() && letter.is_uppercase())
            || (previous.is_uppercase() && letter.is_uppercase() && next_is_lower)
            || previous.is_numeric() != letter.is_numeric()
            || is_cjk(letter)
    }

    fn ends_word(&self, end: usize) -> bool {
        self.at(end)
            .is_none_or(|letter| !letter.is_alphanumeric() || self.starts_word(end))
    }

    fn holds(&self, place: usize, word: &[char]) -> bool {
        self.folded[place..].starts_with(word)
    }

    /// The best places of a word, and how good they are. A place inside a commit's id is none.
    fn find(&self, word: &[char], only_first: bool) -> Option<(Vec<usize>, f64)> {
        let (mut places, mut quality) = (Vec::new(), 0.0);
        let (mut run, mut is_id) = (0..0, false);
        for place in 0..self.folded.len() {
            if self.folded[place] != word[0] || !self.holds(place, word) {
                continue;
            }
            let end = place + word.len();
            if end > run.end {
                run = self.letters_around(place, end);
                let id = &self.folded[run.clone()];
                is_id = id.len() >= 7
                    && id.iter().all(char::is_ascii_hexdigit)
                    && id.iter().any(char::is_ascii_digit);
            }
            if is_id && run.start < place {
                continue;
            }
            let found = match (self.starts_word(place), self.ends_word(end)) {
                (true, true) => 1.0,
                (true, false) => PREFIX,
                _ => INSIDE,
            };
            if found > quality {
                (places, quality) = (vec![place], found);
                if only_first && quality == 1.0 {
                    break;
                }
            } else if found == quality && !only_first {
                places.push(place);
            }
        }
        (!places.is_empty()).then_some((places, quality))
    }

    fn letters_around(&self, start: usize, end: usize) -> Range<usize> {
        let other = |letter: &char| !letter.is_alphanumeric();
        let before = self.letters[..start].iter().rposition(other);
        let after = self.letters[end..].iter().position(other);
        before.map_or(0, |at| at + 1)..after.map_or(self.letters.len(), |at| end + at)
    }

    /// Where the words stand together as typed, each of them whole.
    fn together(&self, words: &[Vec<char>], exact: bool) -> Option<usize> {
        if words.len() < 2 {
            return None;
        }
        (0..self.folded.len()).find(|&start| {
            let Some(end) = self.follow(start, words, exact) else {
                return false;
            };
            let joined = |place: Option<usize>| {
                let letter = place.and_then(|place| self.at(place));
                !exact && letter.is_some_and(char::is_alphanumeric)
            };
            self.starts_word(start)
                && self.ends_word(end)
                && !joined(start.checked_sub(1))
                && !joined(Some(end))
        })
    }

    /// The end of the words when they all follow from here, in one paragraph.
    fn follow(&self, start: usize, words: &[Vec<char>], exact: bool) -> Option<usize> {
        let mut place = start;
        for (at, word) in words.iter().enumerate() {
            if at > 0 {
                let rest = self.letters[place..].iter();
                let gap = rest.take_while(|letter| letter.is_whitespace()).count();
                let lines = self.letters[place..place + gap].iter();
                let lines = lines.filter(|letter| **letter == '\n').count();
                let too_far = gap == 0 || lines > 1 || (exact && gap > GAP);
                if too_far || (lines == 1 && self.is_heading(place)) {
                    return None;
                }
                place += gap;
            }
            if !self.holds(place, word) {
                return None;
            }
            place += word.len();
        }
        Some(place)
    }

    /// A heading is shown apart from the line below it.
    fn is_heading(&self, place: usize) -> bool {
        let start = self.letters[..place]
            .iter()
            .rposition(|letter| *letter == '\n');
        let line: String = self.letters[start.map_or(0, |at| at + 1)..place]
            .iter()
            .collect();
        let marks = line.trim_start_matches(' ');
        let rest = marks.trim_start_matches('#');
        let count = marks.len() - rest.len();
        line.len() - marks.len() <= 3
            && (1..=6).contains(&count)
            && rest.chars().next().is_none_or(char::is_whitespace)
    }
}

struct Fit {
    quality: f64,
    /// Where a line of the results should begin to show it.
    at: usize,
}

struct Matcher {
    query: Query,
    long: Vec<Vec<char>>,
    short: Vec<Vec<char>>,
    words: Vec<Vec<char>>,
}

impl Matcher {
    fn new(query: Query) -> Self {
        let letters = |words: &[String]| -> Vec<Vec<char>> {
            words
                .iter()
                .map(|word| word.chars().map(fold).collect())
                .collect()
        };
        Matcher {
            long: letters(&query.long),
            short: letters(&query.short),
            words: letters(&query.words),
            query,
        }
    }

    fn holds_short(&self, text: &Text) -> bool {
        let holds = |word: &Vec<char>| (0..text.folded.len()).any(|place| text.holds(place, word));
        self.short.iter().all(holds)
    }

    fn fit(&self, text: &Text) -> Option<Fit> {
        let (mut quality, mut places): (f64, _) = (1.0, Vec::new());
        let only_first = self.words.len() == 1;
        for (at, word) in self.long.iter().chain(&self.short).enumerate() {
            let (found, worth) = text.find(word, only_first)?;
            // A short word has to start one: "fts" is not in "drafts".
            if worth == INSIDE && word.len() < 4 {
                return None;
            }
            if at < self.long.len() {
                quality = quality.min(worth);
            }
            places.push(found);
        }
        if let Some(at) = text.together(&self.words, self.query.exact) {
            let quality = quality + TOGETHER;
            return Some(Fit { quality, at });
        }
        if self.query.exact && (self.words.len() > 1 || quality < 1.0) {
            return None;
        }
        let (start, length) = shortest(&places);
        let near = length <= NEAR_LETTERS;
        if self.long.len() > 1 && near {
            quality += NEAR;
        }
        let at = if !self.short.is_empty() && !near {
            shortest(&places[..self.long.len()]).0
        } else {
            start
        };
        Some(Fit { quality, at })
    }
}

/// The shortest part of a text with one place of each word: its start and length.
fn shortest(places: &[Vec<usize>]) -> (usize, usize) {
    let mut all: Vec<(usize, usize)> = places
        .iter()
        .enumerate()
        .flat_map(|(word, places)| places.iter().map(move |place| (*place, word)))
        .collect();
    all.sort_unstable();
    let mut counts = vec![0_usize; places.len()];
    let (mut covered, mut left) = (0, 0);
    let mut best = (all.first().map_or(0, |first| first.0), usize::MAX);
    for &(place, word) in &all {
        counts[word] += 1;
        covered += usize::from(counts[word] == 1);
        while covered == places.len() {
            let (first, word) = all[left];
            if place - first < best.1 {
                best = (first, place - first);
            }
            counts[word] -= 1;
            covered -= usize::from(counts[word] == 0);
            left += 1;
        }
    }
    best
}

/// The text as a person reads it: a link by its name. The original stores that beside a message
/// when it is not the same. The secret end of a webhook's address is never shown.
pub fn readable(text: &str, is_readable: bool) -> String {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        let address = r#"(?:<[^<>\n]*>|[^\s()]*(?:\([^\s()]*\)[^\s()]*)*)(?:[ \t]+"[^"\n]*")?"#;
        Regex::new(&format!(r"!?\[((?:\\.|[^\[\]\\\n])*)\]\({address}\)")).expect("a good pattern")
    });
    static ESCAPED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\([!-/:-@\[-`{-~])").expect("a good pattern"));
    static HOOK: LazyLock<Regex> = LazyLock::new(|| {
        let address = r#"/(?:v1\\*/hooks\\*/[0-9a-f]{16}|api\\*/hooks)\\*/[^/\s"'\\]+\\*/"#;
        Regex::new(&format!("({address})(?:[A-Za-z0-9_-]|%[0-9a-fA-F]{{2}})+"))
            .expect("a good pattern")
    });
    let mut text = text.to_owned();
    if !is_readable && text.contains("](") {
        let name = |found: &regex::Captures| ESCAPED.replace_all(&found[1], "$1").into_owned();
        text = LINK.replace_all(&text, name).into_owned();
    }
    if text.contains("hooks") {
        text = HOOK.replace_all(&text, "$1[withheld]").into_owned();
    }
    text
}

fn snippet(text: &[char], at: usize) -> String {
    // The match has to be near the start, because a result shows one line.
    let mut start = at.saturating_sub(SNIPPET_LEAD);
    if start > 0
        && let Some(space) = text[start..at]
            .iter()
            .position(|letter| letter.is_whitespace())
    {
        start += space + 1;
    }
    let joined =
        |letter: char| is_combining_mark(letter) || matches!(letter, '\u{200d}' | '\u{fe0f}');
    while start < at && joined(text[start]) {
        start += 1;
    }
    let end = text.len().min(start + 2 * SNIPPET);
    let part: String = text[start..end].iter().collect();
    let shown = part.replace("**", "").replace('`', "");
    let shown: Vec<_> = shown.split_whitespace().collect();
    let shown = shown.join(" ");
    let short: String = shown.chars().take(SNIPPET - 2).collect();
    let before = if start > 0 { "…" } else { "" };
    let cut = short.len() < shown.len() || end < text.len();
    let after = if cut { "…" } else { "" };
    format!("{before}{short}{after}")
}

/// Stands in a message that has only files, for the agent.
const ONLY_FILES: &str = "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";

struct Hit {
    message: String,
    project: String,
    source: String,
    created: Option<String>,
    text: Vec<char>,
    fit: Fit,
    /// Messages of this thread that fit as well as this one.
    count: usize,
}

/// What a thread is worth beside its messages: how much it was used, and what was chosen before.
struct Use {
    boost: f64,
    picked_at: f64,
}

fn decay(age: f64) -> f64 {
    (-age.max(0.0) / HALF_LIFE).exp2()
}

/// The last time that this thread was chosen for these words, or for longer ones they begin.
fn picked_at(opens: &Value, query: &str, now: f64) -> f64 {
    let (mut exact, mut latest) = (0.0_f64, 0.0_f64);
    for pick in opens["picks"].as_array().into_iter().flatten() {
        let (words, at) = (
            pick["query"].as_str().unwrap_or_default(),
            pick["at"].as_f64().unwrap_or(0.0),
        );
        if now - at > PICK_LASTS {
            continue;
        }
        if words == query {
            exact = exact.max(at);
        } else if query.chars().count() >= 3 && words.starts_with(query) {
            latest = latest.max(at);
        }
    }
    if exact > 0.0 { exact } else { latest }
}

fn uses(
    connection: &Connection,
    threads: &[&String],
    query: &str,
    now: f64,
) -> Result<HashMap<String, Use>, Failure> {
    let mut statement = connection.prepare_cached(
        "SELECT t.thread_id, json_extract(t.payload_json, '$.opens'),
           json_extract(t.payload_json, '$.createdAt'),
           (SELECT m.updated_at FROM orchestration_v2_projection_messages m
             WHERE m.thread_id = t.thread_id AND m.role = 'user'
               AND coalesce(json_extract(m.payload_json, '$.createdBy'), 'user') = 'user'
               AND json_extract(m.payload_json, '$.scheduledTaskId') IS NULL
             ORDER BY m.updated_at DESC, m.message_id DESC LIMIT 1),
           EXISTS (SELECT 1 FROM orchestration_v2_projection_messages m
             WHERE m.thread_id = t.thread_id AND m.role = 'user'),
           json_extract(t.payload_json, '$.createdBy'),
           json_extract(t.payload_json, '$.settledOverride') IS 'settled',
           json_extract(t.payload_json, '$.pinnedAt') IS NOT NULL
         FROM orchestration_v2_projection_threads t
         WHERE t.thread_id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = statement.query([json!(threads).to_string()])?;
    let mut found = HashMap::new();
    while let Some(row) = rows.next()? {
        let opens: Option<String> = row.get(1)?;
        let opens: Value = opens
            .and_then(|opens| serde_json::from_str(&opens).ok())
            .unwrap_or_default();
        let (created, written): (Option<String>, Option<String>) = (row.get(2)?, row.get(3)?);
        let (has_message, created_by): (bool, Option<String>) = (row.get(4)?, row.get(5)?);
        let made_by_agent = created_by.is_some_and(|by| by != "user") || has_message;
        let boost = if written.is_none() && opens.is_null() && made_by_agent {
            // Nobody ever looked at it.
            0.65
        } else {
            let active = written.or(created).and_then(|time| time::millis(&time));
            let recent = active.map_or(0.0, |at| decay(now - at as f64));
            let opened = opens["scoredAt"].as_f64().or(opens["openedAt"].as_f64());
            let score = opens["score"].as_f64().unwrap_or(0.0);
            let often = score * opened.map_or(0.0, |at| decay(now - at));
            let settled = if row.get(6)? { 0.15 } else { 0.0 };
            let pinned = if row.get(7)? { 0.15 } else { 0.0 };
            (1.0 + recent + 0.5 * (1.0 + often).log2() + pinned - settled).min(2.5)
        };
        let picked_at = picked_at(&opens, query, now);
        found.insert(row.get(0)?, Use { boost, picked_at });
    }
    Ok(found)
}

/// Threads that a person can find: not those of helpers, side chats and steps, and none that were
/// archived, deleted or moved away.
const FINDABLE: &str = "t.deleted_at IS NULL AND t.archived_at IS NULL AND p.deleted_at IS NULL
    AND json_extract(t.payload_json, '$.lineage.relationshipToParent') IS NOT 'subagent'
    AND json_extract(t.payload_json, '$.lineage.sideChat') IS NOT 1
    AND json_extract(t.payload_json, '$.lineage.workflowStep') IS NOT 1
    AND json_type(t.payload_json, '$.delegatedFrom') IS NOT 'object'
    AND json_extract(t.payload_json, '$.handoff.state') IS NOT 'departed'";

/// Messages that the thread shows by themselves: an answer stands in its question, and what never
/// ran or was taken back is not there.
const SHOWN: &str = "m.streaming = 0
    AND (m.role = 'assistant' OR (m.role = 'user'
      AND coalesce(json_extract(m.payload_json, '$.createdBy'), 'user') = 'user'))
    AND m.message_id NOT LIKE 'async-answer:%'
    AND NOT EXISTS (
      SELECT 1 FROM orchestration_v2_projection_runs r
      WHERE r.run_id = m.run_id AND (r.status = 'rolled_back' OR (r.status = 'cancelled'
        AND NOT EXISTS (
          SELECT 1 FROM orchestration_v2_projection_turn_items i
          WHERE i.thread_id = m.thread_id AND i.type IN ('user_message', 'assistant_message')
            AND json_valid(i.payload_json)
            AND json_extract(i.payload_json, '$.messageId') = +m.message_id AND i.run_id = r.run_id
            AND (json_extract(i.payload_json, '$.inputIntent') IS NOT 'queued_turn'
              OR json_extract(r.payload_json, '$.startedAt') IS NOT NULL)))))";

/// The best message of each thread that has the words, the best thread first.
pub fn find(
    connection: &Connection,
    asked: &str,
    projects: &Value,
    limit: usize,
    now: i64,
) -> Result<Vec<Value>, Failure> {
    let query = Query::new(asked);
    if query.long.is_empty() {
        return Ok(Vec::new());
    }
    let lookup = query.lookup();
    let candidates = match &lookup {
        Some((table, _)) => {
            // Two letters stand in many messages, and the other words are only checked below, so
            // all of those are read.
            let limit = if *table == "orchestration_v2_message_search" {
                format!("LIMIT {CANDIDATES}")
            } else {
                String::new()
            };
            format!(
                "SELECT rowid AS place FROM {table} WHERE {table} MATCH ?1 ORDER BY rowid DESC {limit}"
            )
        }
        None => format!(
            "SELECT rowid AS place FROM orchestration_v2_projection_messages
             WHERE ?1 IS NULL AND rowid > (SELECT coalesce(max(rowid), 0)
               FROM orchestration_v2_projection_messages) - {SCANNED}"
        ),
    };
    let mut statement = connection.prepare_cached(&format!(
        "WITH candidates AS MATERIALIZED ({candidates})
         SELECT m.message_id, m.thread_id, t.project_id, m.role, m.created_at,
           m.search_text IS NOT NULL, coalesce(m.search_text, json_extract(m.payload_json, '$.text'))
         FROM candidates
         CROSS JOIN orchestration_v2_projection_messages m ON m.rowid = candidates.place
         JOIN orchestration_v2_projection_threads t ON t.thread_id = m.thread_id
         JOIN projection_projects p ON p.project_id = t.project_id
         WHERE {FINDABLE} AND {SHOWN}
           AND (?2 IS NULL OR t.project_id IN (SELECT value FROM json_each(?2)))
         ORDER BY candidates.place DESC"
    ))?;
    let projects = projects.is_array().then(|| projects.to_string());
    let picked = query.picked();
    let most = if query.exact && query.words.len() > 1 {
        CANDIDATES
    } else {
        HITS
    };
    let matcher = Matcher::new(query);
    let mut rows = statement.query(params![lookup.map(|(_, words)| words), projects])?;
    let mut read = 0;
    let mut best: HashMap<String, Hit> = HashMap::new();
    while let Some(row) = rows.next()? {
        let Some(text) = row.get_ref(6)?.as_str_or_null()? else {
            continue;
        };
        if text.trim_start_matches("Ultrathink:").trim_start() == ONLY_FILES {
            continue;
        }
        let text = Text::new(&readable(text, row.get(5)?));
        if !matcher.holds_short(&text) {
            continue;
        }
        read += 1;
        if read > most {
            break;
        }
        let Some(fit) = matcher.fit(&text) else {
            continue;
        };
        let thread: String = row.get(1)?;
        let mut hit = Hit {
            message: row.get(0)?,
            project: row.get(2)?,
            source: row.get(3)?,
            created: row.get(4)?,
            text: text.letters,
            fit,
            count: 1,
        };
        if let Some(known) = best.get_mut(&thread) {
            if hit.fit.quality < known.fit.quality {
                continue;
            }
            if hit.fit.quality == known.fit.quality {
                known.count += 1;
                // What a person wrote is what they remember, and then what was written last.
                let worth = |hit: &Hit| (hit.source == "user", hit.created.clone());
                if worth(&hit) <= worth(known) {
                    continue;
                }
                hit.count = known.count;
            }
        }
        best.insert(thread, hit);
    }
    let uses = uses(
        connection,
        &best.keys().collect::<Vec<_>>(),
        &picked,
        now as f64,
    )?;
    let mut ranked: Vec<_> = best
        .into_iter()
        .filter_map(|(thread, hit)| {
            let used = uses.get(&thread)?;
            let quality = hit.fit.quality;
            let tier = if quality >= 1.0 + TOGETHER {
                2
            } else {
                i32::from(quality >= PREFIX)
            };
            let own = if hit.source == "user" { 1.35 } else { 1.0 };
            let score = (1.0 + (1.0 + hit.count as f64).log2()) * used.boost * own;
            Some(((tier, used.picked_at, quality, score), thread, hit))
        })
        .collect();
    ranked.sort_by(|(one, first, hit), (other, second, than)| {
        other
            .partial_cmp(one)
            .unwrap_or(Ordering::Equal)
            .then_with(|| than.created.cmp(&hit.created))
            .then_with(|| first.cmp(second))
    });
    let shown = ranked.into_iter().take(limit).map(|(_, thread, hit)| {
        json!({
            "hits": hit.count, "threadId": thread, "messageId": hit.message,
            "projectId": hit.project, "source": hit.source,
            "snippet": snippet(&hit.text, hit.fit.at), "messageCreatedAt": hit.created,
            "quality": hit.fit.quality,
        })
    });
    Ok(shown.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tests::{database, thread};

    fn fit(text: &str, query: &str) -> Option<(f64, usize)> {
        let fit = Matcher::new(Query::new(query)).fit(&Text::new(text));
        fit.map(|fit| ((fit.quality * 100.0).round() / 100.0, fit.at))
    }

    #[test]
    fn rates_matches_as_the_original() {
        // What `messageMatcher` gives.
        for (text, query, wanted) in [
            ("fix the login page", "login", Some((1.0, 8))),
            ("fix the logins", "login", Some((0.8, 8))),
            ("prelogin", "login", Some((0.3, 3))),
            ("fix the login page", "login page", Some((1.25, 8))),
            ("the page of the login", "login page", Some((1.1, 4))),
            ("fix the login page", "login nothing", None),
            ("the drafts", "fts", None),
            ("a JSONSchema", "schema", Some((1.0, 6))),
            ("Zum Café gehen", "cafe", Some((1.0, 4))),
            ("im Cafe\u{301} gehen", "café", Some((1.0, 3))),
            ("at 7cafe52bb8", "cafe", None),
            ("at 7cafe52bb8", "7cafe52", Some((1.0, 3))),
            ("login\n\npage", "login page", Some((1.1, 0))),
            ("# login\npage", "login page", Some((1.1, 2))),
            ("the page of the login", "\"login page\"", None),
            ("the Login\npage", "“login page”", Some((1.25, 4))),
            ("don’t stop", "don't", Some((1.0, 0))),
            ("where is x the needle", "is needle", Some((1.0, 6))),
            ("foo.ts bar", ".ts", Some((1.0, 3))),
            ("日本語 text", "日本", Some((1.0, 0))),
            ("errorerror", "error", Some((0.8, 0))),
            ("myErrorCode", "error", Some((1.0, 2))),
        ] {
            assert_eq!(fit(text, query), wanted, "{query} in {text}");
        }
        assert!(Query::new("a b").long.is_empty());
        assert_eq!(Query::new("日本").long, ["日本"]);
    }

    #[test]
    fn shows_the_match_near_the_start() {
        let text = format!("{} needle and more", "word ".repeat(100));
        let text: Vec<char> = text.chars().collect();
        let at = text.iter().position(|letter| *letter == 'n').unwrap();
        assert_eq!(snippet(&text, at), "…word word word word needle and more");
        assert!(snippet(&['é'; 500], 300).chars().count() <= SNIPPET);
        assert_eq!(
            readable(
                r#"see [\_\_init\_\_.py](src/a(1).py), ![a b](<x y> "t") (ok)"#,
                false
            ),
            "see __init__.py, a b (ok)"
        );
        assert_eq!(
            readable("http://x/api/hooks/a1/secret-end now", true),
            "http://x/api/hooks/a1/[withheld] now"
        );
    }

    #[test]
    fn finds_old_messages_and_puts_the_best_thread_first() {
        let (folder, connection) = database();
        connection
            .execute(
                "INSERT INTO projection_projects (project_id, title, workspace_root, scripts_json,
                   created_at, updated_at) VALUES ('p', 'p', '/p', '[]', 'a', 'a')",
                [],
            )
            .unwrap();
        let mut count = 0;
        let mut say = |thread: &str, role: &str, text: &str| {
            count += 1;
            let created = time::iso(count * 1000);
            let payload = json!({ "text": text, "createdBy": "user" }).to_string();
            let id = format!("m{count}");
            let pairs = text.contains("日本語").then_some("日本 本語");
            connection
                .prepare_cached(
                    "INSERT INTO orchestration_v2_projection_messages (message_id, thread_id, role,
                       streaming, created_at, updated_at, payload_json, cjk_bigrams)
                     VALUES (?1, ?2, ?3, 0, ?4, ?4, ?5, ?6)",
                )
                .unwrap()
                .execute(params![id, thread, role, created, payload, pairs])
                .unwrap();
        };
        for id in ["old", "part", "often", "talk", "gone"] {
            thread(&connection, id, None);
        }
        say("old", "user", "Where is the needle?");
        say("part", "assistant", "many needles 日本語");
        for _ in 0..3 {
            say("often", "assistant", "a needle again");
        }
        say("gone", "user", "a needle");
        connection.execute_batch("BEGIN").unwrap();
        for _ in 0..SCANNED + 10 {
            say("talk", "assistant", "about something else");
        }
        connection.execute_batch("COMMIT").unwrap();
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET archived_at = 'b' WHERE thread_id = 'gone'",
                [],
            )
            .unwrap();
        let find = |words: &str| {
            let found = find(&connection, words, &Value::Null, 50, 100_000_000).unwrap();
            let threads = found.iter().map(|hit| hit["threadId"].as_str().unwrap());
            threads.map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(find("needle"), ["old", "often", "part"]);
        assert_eq!(find("where needle"), ["old"]);
        assert_eq!(find("\"the needle\""), ["old"]);
        assert_eq!(find("日本"), ["part"]);
        assert!(find("日本 nothing").is_empty());
        assert!(find("ne").is_empty());
        // The one that was chosen for these words before comes first.
        connection
            .execute(
                "UPDATE orchestration_v2_projection_threads SET payload_json = json_set(payload_json,
                   '$.opens', json('{\"openedAt\":1,\"score\":1,\"picks\":[{\"query\":\"needle\",\"at\":99000000}]}'))
                 WHERE thread_id = 'often'",
                [],
            )
            .unwrap();
        assert_eq!(find("need"), ["often", "old", "part"]);
        let other = json!(["q"]);
        let none = super::find(&connection, "needle", &other, 50, 0).unwrap();
        assert!(none.is_empty());
        drop(connection);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
