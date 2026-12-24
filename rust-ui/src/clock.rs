//! Times as the server writes them, and the words the screens use for them.

use chrono::{DateTime, Local};

/// Milliseconds since 1970.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn iso_now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn parse(text: &str) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(text).ok()?.timestamp_millis())
}

/// How long ago, as in the thread list: `now`, `5m`, `3h` or `2d`.
pub fn ago(at: i64, now: i64) -> String {
    let minutes = (now - at).max(0) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1440),
    }
}

/// How long something has been running, in the thread list.
pub fn running(from: i64, now: i64) -> String {
    let seconds = (now - from).max(0) / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    }
}

/// How long a turn took, as in `Worked for 1.5s`.
pub fn took(milliseconds: i64) -> String {
    let milliseconds = milliseconds.max(0);
    if milliseconds < 1000 {
        return format!("{}ms", milliseconds.max(1));
    }
    if milliseconds < 10_000 {
        return format!("{}s", (milliseconds as f64 / 100.0).round() / 10.0);
    }
    let total = (milliseconds + 500) / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    match (hours, minutes, seconds) {
        (0, 0, _) => format!("{seconds}s"),
        (0, ..) => format!("{minutes}m {seconds}s"),
        (_, 0, 0) => format!("{hours}h"),
        (_, 0, _) => format!("{hours}h {seconds}s"),
        _ => format!("{hours}h {minutes}m {seconds}s"),
    }
}

/// The time on the clock, such as `5:29 PM`, with the day in front when it was not today.
pub fn stamp(at: i64, now: i64) -> String {
    let local = |ms| DateTime::from_timestamp_millis(ms).map(|time| time.with_timezone(&Local));
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let format = if at.date_naive() == now.date_naive() { "%-I:%M %p" } else { "%b %-d, %-I:%M %p" };
    at.format(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_in_the_web_app() {
        assert_eq!(ago(0, 59_999), "now");
        assert_eq!(ago(0, 60_000), "1m");
        assert_eq!(ago(0, 3 * 3_600_000), "3h");
        assert_eq!(ago(0, 49 * 3_600_000), "2d");
        assert_eq!(running(0, 26_900), "26s");
        assert_eq!(running(0, 3_720_000), "1h 2m");
        assert_eq!(took(1_520), "1.5s");
        assert_eq!(took(2_000), "2s");
        assert_eq!(took(120_000), "2m 0s");
        assert_eq!(parse("1970-01-01T00:00:01.500Z"), Some(1_500));
    }
}
