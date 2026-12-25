//! Which parts of a finished turn stay on the screen when its work is folded, as `turnFoldReplies.ts` of the web app
//! decides it.

use crate::model::Item;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is written here")
}

static RICH: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)(?:^#{1,6}\s+\S|^```|^\|.+\|\s*$)"));
static LIST: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*(?:[-*+]|\d+\.)\s+\S"));
/// Notes on what the agent does now, such as "Let me check" or "I'm running".
static NOTE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:now )?(?:let me|i(?:['’]ll| will| am|['’]m) (?:now |going to )?(?:check|read|look|inspect|run|",
        r"search|edit|update|fix|test|verify|start|open|create|write|build|investigate|fetch|pull|push|commit|wait|",
        r"watch|review|compare|trace|find|grep|scan|query|continue|proceed|try|clean|kill|stop)|i(?:['’]m| am) ",
        r"(?:now |still |currently )?(?:checking|reading|looking|inspecting|running|searching|editing|updating|",
        r"fixing|testing|verifying|starting|opening|creating|writing|building|investigating|fetching|pulling|",
        r"pushing|committing|waiting|watching|reviewing|comparing|tracing|finding|grepping|scanning|querying|",
        r"continuing|proceeding|trying|cleaning|killing|stopping))\b",
    ))
});
/// "Let me" also begins answers, such as "Let me be clear: …".
static OPENER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:now )?let me\s+(?:just |briefly )?(?:take a (?:moment|second) to )?(?:know|be (?:clear|honest|",
        r"direct|upfront|explicit)|summari[sz]e|explain|clarify|recap|answer|restate|reiterate)\b",
    ))
});
/// Tools for waiting or tidying up after the answer.
static HOUSEKEEPING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)(?:^|[._:/-])(?:watch_pull_request|unwatch_pull_request|link_pull_requests?|link_issue|",
        r"t3_background_wait|taskstop|manage_task|t3_preview_close|preview_close|device_close|t3_thread_organize)$",
    ))
});
static PAUSE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)(?:^|[\s._:/-])(?:askuserquestion|ask_question|request_secret)$"));

fn is_note(text: &str) -> bool {
    text.chars().count() < 320
        && !text.contains("\n\n")
        && !RICH.is_match(text)
        && !LIST.is_match(text)
        && NOTE.is_match(text)
        && !OPENER.is_match(text)
}

fn is_answer(item: &Item) -> bool {
    item.kind == "assistant_message"
}

fn is_async(item: &Item) -> bool {
    is_answer(item) && item.field("delivery") == "async"
}

fn has_phase(item: &Item, phase: &str) -> bool {
    item.field("phase") == phase
}

fn is_pause(item: &Item) -> bool {
    matches!(
        item.kind.as_str(),
        "user_input_request"
            | "approval_request"
            | "secret_request"
            | "link_request"
            | "feedback_request"
            | "handoff_request"
    ) || PAUSE.is_match(item.field("toolName"))
}

/// The answer just before this place, going back over thoughts and over what `skips` accepts.
fn before<'a>(items: &[&'a Item], place: usize, mut skips: impl FnMut(&Item) -> bool) -> Option<&'a Item> {
    let item = items[..place].iter().rev().find(|item| item.kind != "reasoning" && !skips(item))?;
    is_answer(item).then_some(*item)
}

/// The answers of a finished turn that stay besides its last one: what the agent said before the person wrote in
/// between, before a question that was answered, on its own, and before a short word at the end.
pub fn kept<'a>(items: &[&'a Item]) -> HashSet<&'a str> {
    let mut kept = HashSet::new();
    for (place, item) in items.iter().enumerate() {
        if is_async(item) {
            kept.insert(item.id.as_str());
        } else if item.more.get("questionAnswer").is_some_and(|answer| !answer.is_null()) {
            let answer = before(items, place, |item| is_async(item) || PAUSE.is_match(item.field("toolName")));
            kept.extend(answer.filter(|item| !has_phase(item, "commentary")).map(|item| item.id.as_str()));
        } else if item.kind == "user_message" {
            let mut paused = false;
            let answer = before(items, place, |item| {
                paused |= is_pause(item);
                is_async(item) || is_pause(item)
            });
            let Some(answer) = answer.filter(|item| !has_phase(item, "commentary")) else { continue };
            let text = answer.text.trim();
            if paused || (text.chars().count() >= 120 && !is_note(text)) {
                kept.insert(answer.id.as_str());
            }
        }
    }
    let last = items.iter().rposition(|item| is_answer(item) && !is_async(item));
    kept.extend(last.and_then(|last| before_sign_off(items, last)));
    kept
}

/// The real answer, when the last one is only a short word after it.
fn before_sign_off<'a>(items: &[&'a Item], last: usize) -> Option<&'a str> {
    let end = items[last].text.trim();
    let letters = end.chars().count();
    if letters > 260 || RICH.is_match(end) || LIST.find_iter(end).count() >= 2 {
        return None;
    }
    let (mut tidying, mut work) = (0, 0);
    let answer = before(items, last, |item| {
        if is_answer(item) {
            return is_async(item) || item.text.trim().chars().count() < 180;
        }
        if HOUSEKEEPING.is_match(item.field("toolName")) {
            tidying += 1;
            return tidying <= 4;
        }
        if is_pause(item) || item.kind == "user_message" {
            return false;
        }
        work += 1;
        work <= 1
    })?;
    let text = answer.text.trim();
    let size = text.chars().count();
    let known = answer.more.get("phase").is_some_and(|phase| !phase.is_null());
    let stays = !known && (work == 0 || size >= 400) && size * 2 >= letters * 3 && !is_note(text);
    stays.then_some(answer.id.as_str())
}

/// What the label above a message of the person says, and whether it is bad news. Such a message joined a running turn.
pub fn delivery(items: &[Item], place: usize) -> Option<(&'static str, Option<&'static str>)> {
    let item = &items[place];
    let joins = |item: &Item| {
        item.kind == "user_message" && matches!(item.field("inputIntent"), "steer" | "promoted_queued_to_steer")
    };
    match (joins(item), item.status.as_str()) {
        (joins, "failed") => Some((if joins { "Steer" } else { "" }, Some("Not sent"))),
        (false, _) => None,
        (true, "cancelled") => Some(("Steer", Some("Cancelled"))),
        // One label is enough for several in a row, unless only the ones before were read.
        (true, _) if place > 0 && joins(&items[place - 1]) && is_unread(&items[place - 1]) == is_unread(item) => None,
        (true, "pending") => Some(("Read at the next step", None)),
        (true, _) => Some(("Steer", None)),
    }
}

/// The agent has not read this message yet, which joins its running turn.
pub fn is_unread(item: &Item) -> bool {
    item.kind == "user_message"
        && item.status == "pending"
        && matches!(item.field("inputIntent"), "steer" | "promoted_queued_to_steer")
}
