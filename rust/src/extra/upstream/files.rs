//! The three files about T3 Code updates, all in format 1: what a cloud task wrote about each release, what
//! the owner chose, and how far another task is with that. Everything read here is text from outside.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const FORMAT: u64 = 1;
const LONGEST_ID: usize = 200;
const LONGEST_LINE: usize = 300;
const LONGEST_TEXT: usize = 3000;
const MOST_RELEASES: usize = 100;
const MOST_ITEMS: usize = 300;
const MOST_COMMITS: usize = 20;

/// Why a file is not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    Damaged,
    /// Written for a newer version of this app.
    Newer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Queued,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub state: State,
    pub at: String,
}

/// A choice that was not sent yet. Without a state it takes an earlier one back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub state: Option<State>,
    pub at: String,
}

/// Puts a change on top. What is chosen already keeps its place in the queue.
pub fn apply(choices: &mut Vec<Choice>, change: &Change) {
    let same = |it: &Choice| it.id == change.id && Some(it.state) == change.state;
    if choices.iter().any(same) {
        return;
    }
    choices.retain(|it| it.id != change.id);
    if let Some(state) = change.state {
        choices.push(Choice {
            id: change.id.clone(),
            state,
            at: change.at.clone(),
        });
    }
}

fn open(text: &str) -> Result<Value, Unusable> {
    let file: Value = serde_json::from_str(text).map_err(|_| Unusable::Damaged)?;
    match file["format"].as_u64() {
        Some(FORMAT) => Ok(file),
        Some(newer) if newer > FORMAT => Err(Unusable::Newer),
        _ => Err(Unusable::Damaged),
    }
}

fn list<'a>(value: &'a Value, name: &str) -> Result<&'a Vec<Value>, Unusable> {
    value[name].as_array().ok_or(Unusable::Damaged)
}

/// Plain words: no control letters, and none that turn the direction of the text around them.
fn plain(value: &Value, most: usize) -> String {
    let hidden = |letter: char| {
        letter.is_control() || matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let text = value.as_str().unwrap_or_default().trim();
    let letters = text.chars().map(|it| if it == '\n' { ' ' } else { it });
    letters.filter(|it| !hidden(*it)).take(most).collect()
}

pub fn is_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= LONGEST_ID && !id.chars().any(char::is_control)
}

fn id_of(value: &Value) -> Option<String> {
    value["id"]
        .as_str()
        .filter(|id| is_id(id))
        .map(str::to_owned)
}

/// The numbers in the name of a release, to put the newest first.
fn numbers(version: &str) -> Vec<u64> {
    let parts = version.split(|letter: char| !letter.is_ascii_digit());
    parts.filter_map(|part| part.parse().ok()).collect()
}

/// The review with only what the page shows, the newest release first.
pub fn review(text: &str) -> Result<Value, Unusable> {
    let file = open(text)?;
    let mut known = HashSet::new();
    let mut releases = Vec::new();
    for release in list(&file, "releases")?.iter().take(MOST_RELEASES) {
        let version = plain(&release["version"], 60);
        if version.is_empty() {
            return Err(Unusable::Damaged);
        }
        let mut items = Vec::new();
        for item in list(release, "items")?.iter().take(MOST_ITEMS) {
            let title = plain(&item["title"], LONGEST_LINE);
            let id = id_of(item).filter(|id| !title.is_empty() && known.insert(id.clone()));
            let Some(id) = id else { continue };
            let one_of = |name: &str, all: [&'static str; 3], other: &'static str| {
                let known = all.into_iter().find(|it| item[name] == *it);
                known.unwrap_or(other)
            };
            let commits = item["commits"].as_array().into_iter().flatten();
            let commits: Vec<_> = commits
                .map(|commit| plain(commit, LONGEST_LINE))
                .filter(|commit| !commit.is_empty())
                .take(MOST_COMMITS)
                .collect();
            items.push(json!({
                "id": id,
                "title": title,
                "what": plain(&item["what"], LONGEST_TEXT),
                "why": plain(&item["why"], LONGEST_TEXT),
                "advice": one_of("advice", ["worth", "maybe", "no"], "maybe"),
                "size": one_of("size", ["small", "medium", "large"], ""),
                "commits": commits,
            }));
        }
        releases.push(json!({
            "version": version,
            "date": plain(&release["date"], 40),
            "url": plain(&release["url"], LONGEST_LINE),
            "verdict": plain(&release["verdict"], LONGEST_TEXT),
            "items": items,
        }));
    }
    releases
        .sort_by_key(|it| std::cmp::Reverse(numbers(it["version"].as_str().unwrap_or_default())));
    Ok(json!({
        "format": FORMAT,
        "checkedAt": plain(&file["checkedAt"], 40),
        "reviewed": plain(&file["reviewed"], 60),
        "releases": releases,
    }))
}

/// How far the rewriting is: the last word about each item.
pub fn progress(text: &str) -> Result<Vec<Value>, Unusable> {
    let file = open(text)?;
    let mut all: Vec<Value> = Vec::new();
    for item in list(&file, "items")? {
        let state = ["working", "ready", "failed"]
            .into_iter()
            .find(|state| item["state"] == *state);
        let (Some(id), Some(state)) = (id_of(item), state) else {
            continue;
        };
        all.retain(|it| it["id"] != id.as_str());
        all.push(json!({ "id": id, "state": state, "note": plain(&item["note"], LONGEST_TEXT) }));
    }
    Ok(all)
}

pub fn queue(text: &str) -> Result<Vec<Choice>, Unusable> {
    let mut all: Vec<Choice> = Vec::new();
    for item in list(&open(text)?, "items")? {
        let choice = Choice::deserialize(item).map_err(|_| Unusable::Damaged)?;
        if !is_id(&choice.id) || all.iter().any(|it| it.id == choice.id) {
            return Err(Unusable::Damaged);
        }
        all.push(choice);
    }
    Ok(all)
}

/// The file for the public repo: ids and dates only.
pub fn queue_file(choices: &[Choice]) -> String {
    let file = json!({ "format": FORMAT, "items": choices });
    serde_json::to_string_pretty(&file).expect("plain data") + "\n"
}

/// What this computer keeps: the queue as it was last seen on GitHub, and what comes on top of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub format: u64,
    #[serde(default)]
    pub sent: Vec<Choice>,
    #[serde(default)]
    pub waiting: Vec<Change>,
    /// The releases of the review that the page has shown.
    #[serde(default)]
    pub seen: Vec<String>,
    /// When GitHub was last asked, in milliseconds since 1970, and whether it answered.
    #[serde(default)]
    pub asked: i64,
    #[serde(default)]
    pub answered: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Kept {
            format: FORMAT,
            sent: Vec::new(),
            waiting: Vec::new(),
            seen: Vec::new(),
            asked: 0,
            answered: false,
        }
    }
}

impl Kept {
    pub fn read(text: &str) -> Result<Self, Unusable> {
        let file = open(text)?;
        Kept::deserialize(&file).map_err(|_| Unusable::Damaged)
    }

    /// What the owner chose, sent or not.
    pub fn choices(&self) -> Vec<Choice> {
        let mut choices = self.sent.clone();
        self.waiting
            .iter()
            .for_each(|change| apply(&mut choices, change));
        choices
    }
}
