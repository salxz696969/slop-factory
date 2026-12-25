//! Times as the server writes them, and the words the screens use for them.

use chrono::{DateTime, Datelike, Local, NaiveDateTime};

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

/// The same with a word: `just now` or `5m ago`.
pub fn ago_in_words(at: i64, now: i64) -> String {
    match ago(at, now).as_str() {
        "now" => "just now".into(),
        time => format!("{time} ago"),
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

/// The time of a message: `5:29 PM` today, `yesterday at 5:29 PM`, `12/23 5:29 PM` before that, with
/// the year when it was another one. The same rule as `formatDayAwareTimestamp` of the web app.
pub fn stamp(at: i64, now: i64) -> String {
    let local = |ms| DateTime::from_timestamp_millis(ms).map(|time| time.with_timezone(&Local).naive_local());
    match (local(at), local(now)) {
        (Some(at), Some(now)) => stamp_of(at, now),
        _ => String::new(),
    }
}

/// A time to come, such as "7:10 AM" or "tomorrow at 7:10 AM". The same rule as `formatUpcomingTimestamp`.
pub fn upcoming(at: i64, now: i64) -> String {
    let local = |ms| DateTime::from_timestamp_millis(ms).map(|time| time.with_timezone(&Local).naive_local());
    let (Some(then), Some(today)) = (local(at), local(now)) else { return String::new() };
    let format = match (then.date() - today.date()).num_days() {
        ..=0 => return stamp(at, now),
        1 => "tomorrow at %-I:%M %p",
        _ if then.year() == today.year() => "%-m/%-d %-I:%M %p",
        _ => "%-m/%-d/%Y %-I:%M %p",
    };
    then.format(format).to_string()
}

fn stamp_of(at: NaiveDateTime, now: NaiveDateTime) -> String {
    let format = match (now.date() - at.date()).num_days() {
        ..=0 => "%-I:%M %p",
        1 => "yesterday at %-I:%M %p",
        _ if at.year() == now.year() => "%-m/%-d %-I:%M %p",
        _ => "%-m/%-d/%Y %-I:%M %p",
    };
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

    #[test]
    fn older_messages_say_their_day() {
        let time = |text| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap();
        let stamp = |at| stamp_of(time(at), time("2026-12-25 00:10"));
        assert_eq!(stamp("2026-12-25 00:05"), "12:05 AM");
        assert_eq!(stamp("2026-12-24 23:55"), "yesterday at 11:55 PM");
        assert_eq!(stamp("2026-12-23 13:38"), "12/23 1:38 PM");
        assert_eq!(stamp("2025-12-31 09:00"), "12/31/2025 9:00 AM");
    }
}
