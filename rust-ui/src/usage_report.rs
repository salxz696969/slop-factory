//! What Claude Code answers to `/usage`: a page of numbers. In the chat it is one line, which opens like a tool call.

use crate::model::Item;

/// Whether an entry is such an answer.
pub fn is_report(item: &Item) -> bool {
    item.kind == "assistant_message"
        && item.text.trim_start().starts_with("You are currently using your ")
        && limits(&item.text).next().is_some()
}

/// The name of each limit, how much of it is used in percent, and when it begins again.
fn limits(text: &str) -> impl Iterator<Item = (&str, u32, &str)> {
    text.lines().filter_map(|line| {
        let (name, rest) = line.trim().strip_prefix("Current ")?.split_once(": ")?;
        let (used, rest) = rest.split_once("% used")?;
        let resets = rest.split_once("resets ").map_or("", |(_, when)| when.split(" (").next().unwrap_or_default());
        Some((name, used.parse().ok()?, resets))
    })
}

/// The one line. A limit that is reached is all that matters.
pub fn summary(text: &str) -> String {
    if let Some((_, _, resets)) = limits(text).find(|(_, used, _)| *used >= 100) {
        let end = if resets.is_empty() { String::new() } else { format!(" · resets {resets}") };
        return format!("Usage limit reached{end}");
    }
    let all: Vec<_> = limits(text).map(|(name, used, _)| format!("{name} {used}%")).collect();
    format!("Usage · {}", all.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_one_line() {
        let text = |session: u32| {
            format!(
                "You are currently using your subscription to power your Claude Code usage\n\nCurrent session: {session}% used · 1h of 5h · resets Jan 1, 2027 at 2am (Asia/Tokyo)\nCurrent week (all models): 14% used · resets Jan 5\n\nLast 24h"
            )
        };
        assert_eq!(summary(&text(40)), "Usage · session 40%, week (all models) 14%");
        assert_eq!(summary(&text(100)), "Usage limit reached · resets Jan 1, 2027 at 2am");
        let item = |text: String| Item { kind: "assistant_message".into(), text, ..Item::default() };
        assert!(is_report(&item(text(3))));
        assert!(!is_report(&item("You are currently using your laptop.".into())));
        assert!(!is_report(&item(format!("It says:\n{}", text(3)))));
    }
}
