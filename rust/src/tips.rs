//! Tips for the line above the message box: how often the commands of the app were used, and at most once
//! a day a few suggestions of a small model.
//!
//! The model gets counts of the commands in `COMMANDS` and nothing else of the log: no projects,
//! threads, sites, accounts, times, paths or texts. `summary` makes it from that list, so a new kind of event in the log
//! cannot get into it by itself.

use crate::App;
use crate::activity;
use crate::core;
use crate::time;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A command that a tip can be about.
pub struct Known {
    pub id: &'static str,
    pub name: &'static str,
    /// A click on the tip does it. What sends, stops, closes or changes something is only explained.
    pub harmless: bool,
    /// Worth a tip when it was never used.
    pub useful: bool,
}

const fn known(id: &'static str, name: &'static str, harmless: bool, useful: bool) -> Known {
    Known {
        id,
        name,
        harmless,
        useful,
    }
}

pub const COMMANDS: [Known; 39] = [
    known("commandPalette.toggle", "Find any command", true, true),
    known("filePicker.toggle", "Open a file by its name", true, true),
    known(
        "projectSearch.toggle",
        "Search in all files of the project",
        true,
        true,
    ),
    known("chat.find", "Find words in this thread", true, true),
    known("chat.focus", "Go back to the message box", true, true),
    known("idea.write", "Write down an idea", true, true),
    known(
        "composer.context",
        "Choose the size of the context window",
        true,
        true,
    ),
    known(
        "view.reopenClosed",
        "Open the last closed view again",
        true,
        true,
    ),
    known(
        "floatingChat.toggle",
        "Open a chat that floats over the window",
        true,
        true,
    ),
    known("side-chat", "Ask something beside this chat", false, true),
    known(
        "thread.next",
        "Switch between the last threads",
        false,
        true,
    ),
    known(
        "thread.settle",
        "Move the open thread to Archive",
        false,
        true,
    ),
    known("chat.new", "Start a new thread", true, false),
    known(
        "chat.newWithoutProject",
        "Start a new thread without a project",
        true,
        false,
    ),
    known(
        "sidebar.toggle",
        "Show or hide the thread list",
        true,
        false,
    ),
    known("terminal.toggle", "Show or hide the terminal", true, false),
    known("diff.toggle", "Show or hide the changes", true, false),
    known("preview.toggle", "Show or hide the browser", true, false),
    known("layout.files", "Show or hide the files", true, false),
    known(
        "rightPanel.toggle",
        "Show or hide the views beside the chat",
        true,
        false,
    ),
    known(
        "rightPanel.toggleMaximized",
        "Make the views as wide as the window",
        true,
        false,
    ),
    known("rightPanel.close", "Close the view in front", false, false),
    known(
        "navigation.back",
        "Go back to the thread before",
        true,
        false,
    ),
    known(
        "navigation.forward",
        "Go forward to the next thread",
        true,
        false,
    ),
    known("usage.open", "Show usage and limits", true, false),
    known("modelPicker.toggle", "Choose the model", true, false),
    known("composer.mode", "Choose what the agent may do", true, false),
    known("window.new", "Open another window", true, false),
    known("project.existing", "Open another project", true, false),
    known("project.folder", "Open a folder as a project", true, false),
    known(
        "project.close",
        "Close the project tab in front",
        false,
        false,
    ),
    known("thread.stop", "Stop the reply", false, false),
    known(
        "thread.steerQueuedMessage",
        "Send the first waiting message now",
        false,
        false,
    ),
    known(
        "thread.editQueuedMessage",
        "Change the last waiting message",
        false,
        false,
    ),
    known(
        "thread.copyReference",
        "Copy a link to the open thread",
        false,
        false,
    ),
    known("thread.pin", "Pin the open thread", false, false),
    known(
        "thread.undo",
        "Take back the last change in the thread list",
        false,
        false,
    ),
    known("preview.refresh", "Load the page again", true, false),
    known("preview.find", "Find words on the page", true, false),
];

pub fn find(id: &str) -> Option<&'static Known> {
    COMMANDS.iter().find(|known| known.id == id)
}

/// Used so often with its keys lately, a command needs no tip.
pub const LEARNED: u64 = 3;
/// So far back a command counts as used now, and so far as used ever.
const LATELY: i64 = 14 * DAY;
const EVER: i64 = 90 * DAY;
const DAY: i64 = 24 * 3_600_000;
/// Two commands belong together when no more than this lies between them.
const TOGETHER: i64 = 60_000;
/// So many commands since the last time are worth another question to the model.
const ENOUGH: usize = 40;
const MOST_TIPS: usize = 3;
const LONGEST_REASON: usize = 100;
const LIMIT: Duration = Duration::from_secs(90);
/// What the model said last, beside the log.
const FILE: &str = "suggested-tips.json";

/// The keys of the commands, as the window that asks shows them.
pub fn is_keys(keys: &Value) -> bool {
    static KEYS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^((Ctrl|Alt|Shift)\+){0,3}(\S|[A-Z][a-z0-9]{1,11})$").expect("a valid pattern")
    });
    let fits = |(id, label): (&String, &Value)| {
        find(id).is_some() && label.as_str().is_some_and(|label| KEYS.is_match(label))
    };
    keys.as_object().is_some_and(|keys| keys.iter().all(fits))
}

/// One use of a known command: when, which one, and whether by its keys.
struct Use {
    at: i64,
    id: &'static str,
    keys: bool,
}

/// The only place that reads the log for tips.
fn uses(events: &[Value]) -> Vec<Use> {
    let read = |event: &Value| {
        let command = event["type"] == "command";
        let known = find(event["name"].as_str()?).filter(|_| command)?;
        Some(Use {
            at: time::millis(event["at"].as_str()?)?,
            id: known.id,
            keys: event["keys"].is_string(),
        })
    };
    let mut all: Vec<Use> = events.iter().filter_map(read).collect();
    // The windows write to one log, so its lines are only nearly in order.
    all.sort_by_key(|one| one.at);
    all
}

/// By command: how often without its keys, and with them.
fn counts(uses: &[Use]) -> BTreeMap<&'static str, (u64, u64)> {
    let mut all: BTreeMap<_, (u64, u64)> = BTreeMap::new();
    for one in uses {
        let count = all.entry(one.id).or_default();
        *(if one.keys { &mut count.1 } else { &mut count.0 }) += 1;
    }
    all
}

/// All that the model gets to know.
fn summary(uses: &[Use], keys: &Value) -> Value {
    let counts = counts(uses);
    let commands: Vec<Value> = COMMANDS
        .iter()
        .map(|known| {
            let (clicks, with_keys) = counts.get(known.id).copied().unwrap_or_default();
            let mut out =
                json!({ "command": known.id, "does": known.name, "times": clicks + with_keys });
            if let Some(label) = keys[known.id].as_str() {
                out["keys"] = json!(label);
                out["withKeys"] = json!(with_keys);
            }
            out
        })
        .collect();
    let mut pairs: BTreeMap<_, u64> = BTreeMap::new();
    for pair in uses.windows(2) {
        if pair[0].id != pair[1].id && pair[1].at - pair[0].at <= TOGETHER {
            *pairs.entry((pair[0].id, pair[1].id)).or_default() += 1;
        }
    }
    let mut pairs: Vec<_> = pairs.into_iter().filter(|(_, times)| *times >= 3).collect();
    pairs.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
    let pairs = pairs.into_iter().take(12);
    let often: Vec<Value> = pairs
        .map(|((first, then), times)| json!({ "first": first, "then": then, "times": times }))
        .collect();
    json!({ "commands": commands, "often": often })
}

/// What is left of the reason of a model. The app names keys itself, so that none is made up.
fn plain_reason(reason: &str) -> Option<String> {
    static KEYS: LazyLock<Regex> = LazyLock::new(|| {
        let names = r"(?i)\b(ctrl|control|alt|shift|cmd|command key|win|esc|escape|enter|tab|f\d{1,2}|press|hotkey)\b";
        Regex::new(names).expect("a valid pattern")
    });
    let reason = reason.trim().trim_end_matches('.');
    let odd = |letter: char| letter.is_control() || "`*_<>[]{}|#+/\\\"!".contains(letter);
    let fits = !reason.is_empty() && reason.chars().count() <= LONGEST_REASON;
    (fits && !reason.contains(odd) && !KEYS.is_match(reason)).then(|| reason.to_owned())
}

/// The tips of an answer. One that names something else than a command of the list is of no use as a whole.
fn checked(answer: &Value) -> Option<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for tip in answer["tips"].as_array()? {
        let known = find(tip["command"].as_str()?)?;
        if out.iter().all(|other| other["command"] != known.id) {
            let reason = plain_reason(tip["reason"].as_str().unwrap_or_default());
            out.push(json!({ "command": known.id, "reason": reason }));
        }
    }
    out.truncate(MOST_TIPS);
    Some(out)
}

fn suggested(folder: &Path) -> Value {
    let read = std::fs::read_to_string(folder.join(FILE)).unwrap_or_default();
    serde_json::from_str(&read).unwrap_or_default()
}

fn keep(folder: &Path, asked: i64, tips: &[Value]) {
    let kept = json!({ "askedAt": asked, "tips": tips });
    let _ = activity::replace(&folder.join(FILE), kept.to_string().as_bytes());
}

/// Without the log there is nothing left of what was made from it, except when that was.
pub fn forget(folder: &Path) {
    if let Some(asked) = suggested(folder)["askedAt"].as_i64() {
        keep(folder, asked, &[]);
    }
}

fn since(moment: i64) -> String {
    time::iso(moment)
}

/// What a window needs to choose a tip.
pub fn read(folder: &Path, now: i64) -> std::io::Result<Value> {
    let ever = uses(&activity::read(folder, &since(now - EVER))?);
    let lately = ever.partition_point(|one| one.at < now - LATELY);
    let recent = counts(&ever[lately..]);
    let mut all = Map::new();
    for id in counts(&ever).into_keys() {
        let (clicks, keys) = recent.get(id).copied().unwrap_or_default();
        all.insert(id.to_owned(), json!({ "clicks": clicks, "keys": keys }));
    }
    // The file can be from an older version, or changed by hand.
    let tips = checked(&suggested(folder)).unwrap_or_default();
    Ok(json!({ "counts": all, "suggested": tips }))
}

/// Whether the model may be asked again, and with what.
fn due(folder: &Path, now: i64, keys: &Value) -> Option<Value> {
    let asked = suggested(folder)["askedAt"].as_i64().unwrap_or(0);
    // A clock that was wrong before must not stop this for ever.
    if (0..DAY).contains(&(now - asked)) {
        return None;
    }
    let uses = uses(&activity::read(folder, &since(now - LATELY)).ok()?);
    let new = uses.iter().filter(|one| one.at > asked || asked > now);
    (new.count() >= ENOUGH).then(|| summary(&uses, keys))
}

/// Asks the small model when it is time for that, and nothing else needs the account. Whatever goes wrong,
/// there are only the tips from the counts.
pub async fn ask_if_due(app: App, keys: Value) {
    static ASKS: AtomicBool = AtomicBool::new(false);
    if ASKS.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = ask(&app, keys).await;
    ASKS.store(false, Ordering::Release);
}

async fn ask(app: &App, keys: Value) -> Option<()> {
    let (folder, now) = (app.identity.data_dir.clone(), time::now_ms());
    if !core::small_text_has_room(app) || core::is_working(app).await? {
        return None;
    }
    let place = folder.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let summary = due(&place, now, &keys)?;
        // Written down before, so that an error does not ask again and again.
        let before = checked(&suggested(&place)).unwrap_or_default();
        keep(&place, now, &before);
        Some(summary)
    });
    let summary = summary.await.ok()??;
    let schema = json!({
        "type": "object", "additionalProperties": false, "required": ["tips"],
        "properties": { "tips": { "type": "array", "items": {
            "type": "object", "additionalProperties": false, "required": ["command", "reason"],
            "properties": { "command": { "type": "string" }, "reason": { "type": "string" } },
        } } },
    });
    let prompt = format!("{}{summary}\n", include_str!("tips.txt"));
    let made = core::small_text(app, &Value::Null, &prompt, &schema, "tips");
    let made = tokio::time::timeout(LIMIT, made).await.ok()?.ok()?;
    let tips = checked(&made)?;
    tokio::task::spawn_blocking(move || keep(&folder, now, &tips))
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn used(minutes_ago: i64, name: &str, keys: Option<&str>) -> Value {
        let mut event =
            json!({ "at": since(NOW - minutes_ago * 60_000), "type": "command", "name": name });
        if let Some(keys) = keys {
            event["keys"] = json!(keys);
        }
        event
    }

    fn folder(events: &[Value]) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("slop-tips-{}", time::uuid()));
        std::fs::create_dir_all(&folder).unwrap();
        activity::append(&folder, events).unwrap();
        folder
    }

    #[test]
    fn only_counts_of_known_commands_reach_the_model() {
        // Each of these words stands for something that must not get out.
        let mut events = vec![
            json!({ "at": since(NOW), "type": "message", "project": "SECRET", "threadId": "SECRET", "model": "SECRET", "account": "SECRET" }),
            json!({ "at": since(NOW), "type": "time", "project": "SECRET", "threadId": "SECRET", "page": "SECRET", "panel": "SECRET", "seconds": 7777 }),
            json!({ "at": since(NOW), "type": "site", "host": "SECRET.example", "name": "terminal.toggle" }),
            json!({ "at": since(NOW), "type": "file", "path": "SECRET/file" }),
            json!({ "at": since(NOW), "type": "command", "name": "SECRET" }),
            json!({ "at": since(NOW), "type": "command", "name": "terminal.toggle", "keys": "SECRET", "project": "SECRET", "threadId": "SECRET", "new": "SECRET" }),
        ];
        events.extend((1..5).flat_map(|at| {
            [
                used(at * 10 + 1, "diff.toggle", None),
                used(at * 10, "chat.find", Some("SECRET")),
            ]
        }));
        let summary = summary(&uses(&events), &json!({ "terminal.toggle": "Ctrl+J" }));
        let text = summary.to_string();
        assert!(!text.contains("SECRET") && !text.contains("7777"), "{text}");
        assert!(!text.contains(&since(NOW)[..10]), "{text}");
        let fields = |list: &Value| -> std::collections::BTreeSet<String> {
            let all = list.as_array().unwrap().iter();
            all.flat_map(|one| one.as_object().unwrap().keys().cloned())
                .collect()
        };
        assert!(
            fields(&summary["commands"])
                .iter()
                .eq(["command", "does", "keys", "times", "withKeys"])
        );
        assert!(
            fields(&summary["often"])
                .iter()
                .eq(["first", "then", "times"])
        );
        assert_eq!(summary.as_object().unwrap().len(), 2);
        let terminal = json!({ "command": "terminal.toggle", "does": "Show or hide the terminal", "times": 1, "keys": "Ctrl+J", "withKeys": 1 });
        assert!(summary["commands"].as_array().unwrap().contains(&terminal));
        assert_eq!(
            summary["often"][0],
            json!({ "first": "diff.toggle", "then": "chat.find", "times": 4 })
        );
    }

    #[test]
    fn an_answer_with_another_command_is_thrown_away() {
        let tip = |command: &str, reason: &str| json!({ "command": command, "reason": reason });
        let good = json!({ "tips": [tip("terminal.toggle", "You open it many times a day."), tip("terminal.toggle", "Twice")] });
        let expected =
            json!({ "command": "terminal.toggle", "reason": "You open it many times a day" });
        assert_eq!(checked(&good).unwrap(), [expected]);
        assert!(
            checked(&json!({ "tips": [tip("terminal.toggle", "Fine"), tip("made.up", "No")] }))
                .is_none()
        );
        assert!(checked(&json!({ "title": "x" })).is_none());
        for made_up in [
            "Press Ctrl+Q for it",
            "Use alt and F4",
            "See https://x.example",
            "**bold**",
            "a\nb",
            &"long ".repeat(30),
        ] {
            assert_eq!(plain_reason(made_up), None, "{made_up}");
        }
    }

    #[test]
    fn the_model_is_asked_once_a_day_and_only_with_enough_news() {
        let few: Vec<_> = (0..39)
            .map(|at| used(at, "terminal.toggle", None))
            .collect();
        let place = folder(&few);
        assert!(due(&place, NOW, &json!({})).is_none());
        activity::append(&place, &[used(1, "diff.toggle", None)]).unwrap();
        assert!(due(&place, NOW, &json!({})).is_some());
        keep(&place, NOW, &[]);
        assert!(due(&place, NOW + DAY - 1, &json!({})).is_none());
        // A day later there is nothing new.
        assert!(due(&place, NOW + DAY, &json!({})).is_none());
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_window_gets_the_counts_of_two_weeks_and_what_was_used_before() {
        let day = 24 * 60;
        let place = folder(&[
            used(40 * day, "chat.find", None),
            used(5, "terminal.toggle", None),
            used(3, "terminal.toggle", Some("Ctrl+J")),
            used(2, "unknown", None),
        ]);
        keep(
            &place,
            NOW,
            &[json!({ "command": "chat.find", "reason": "It helps" })],
        );
        let read = read(&place, NOW).unwrap();
        assert_eq!(
            read["counts"],
            json!({ "chat.find": { "clicks": 0, "keys": 0 }, "terminal.toggle": { "clicks": 1, "keys": 1 } })
        );
        assert_eq!(read["suggested"][0]["command"], "chat.find");
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn keys_are_only_keys() {
        for label in ["Ctrl+J", "Ctrl+Shift+,", "Alt+Up", "Esc", "Ctrl++"] {
            assert!(is_keys(&json!({ "chat.new": label })), "{label}");
        }
        for wrong in [
            json!({ "chat.new": "tell me a secret" }),
            json!({ "other": "Ctrl+J" }),
            json!("Ctrl+J"),
            json!({ "chat.new": 1 }),
        ] {
            assert!(!is_keys(&wrong), "{wrong}");
        }
    }
}
