//! A cache read is evidence about one request. Providers can evict or refresh individual prefixes.
use crate::app::App;
use crate::clock;
use crate::model::Thread;
use crate::reader::Hint;
use crate::theme::{self, icons, sm, tint};
use eframe::egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warning {
    Soon(i64),
    Uncertain,
}

fn report(thread: &Thread) -> Option<&Value> {
    let last = &thread.last_provider_usage;
    let model = &thread.model_selection;
    let same = last["model"] == model.model && last["instance"] == model.instance_id;
    (same && !thread.is_running() && thread.status == "completed").then_some(&last["usage"])
}

fn minutes(driver: &str, model: &str, usage: &Value) -> Option<i64> {
    let positive = |key: &str| usage[key].as_u64().unwrap_or_default() > 0;
    match driver {
        // Mixed Claude writes have separate deadlines. Warn for the shorter one first.
        "claudeAgent" if positive("cacheWrite5m") => Some(5),
        "claudeAgent" if positive("cacheWrite1h") => Some(60),
        "codex" if positive("cachedInputTokens") || positive("cacheWriteInputTokens") => {
            // The Responses default is a minimum, not an eviction deadline.
            let family = model.split('-').nth(1)?;
            let supported = matches!(family, "6" | "6.1" | "6.2" | "6.3" | "5.6");
            (model.starts_with("gpt-") && supported).then_some(30)
        }
        _ => None,
    }
}

pub fn detail(thread: &Thread) -> Option<String> {
    let usage = report(thread)?;
    let driver = thread.last_provider_usage["driver"].as_str()?;
    let model = &thread.model_selection.model;
    let read = usage["cachedInputTokens"].as_u64();
    let mut text = match read {
        Some(tokens) => format!("Last request on {model} reused {tokens} cached input tokens."),
        None => format!("No cache read count reported for {model}."),
    };
    let timing = match minutes(driver, model, usage) {
        Some(30) => "30 min API default minimum. Codex does not report expiry.",
        Some(60) => "Claude reported a 1 hour cache write.",
        Some(5) => "Claude reported a 5 minute cache write.",
        _ => "Cache expiry unknown.",
    };
    text.push(' ');
    text.push_str(timing);
    Some(text)
}

fn warning(thread: &Thread, now: i64) -> Option<Warning> {
    let usage = report(thread)?;
    let driver = thread.last_provider_usage["driver"].as_str()?;
    let minutes = minutes(driver, &thread.model_selection.model, usage)?;
    let at = clock::parse(usage["updatedAt"].as_str()?)?;
    if thread.latest_run_started_at.is_some_and(|started| at < started) || at > now {
        return None;
    }
    let remaining = minutes * 60_000 - now.saturating_sub(at);
    match remaining {
        60_001.. => None,
        1.. => Some(Warning::Soon((remaining + 999) / 1000)),
        _ => Some(Warning::Uncertain),
    }
}

impl App {
    pub fn cache_warning(&self, thread: &Thread) -> Option<Warning> {
        warning(thread, self.now)
    }
}

impl Warning {
    pub fn color(self) -> Color32 {
        match self {
            Self::Soon(_) => theme::warning_text(),
            Self::Uncertain => theme::muted(),
        }
    }

    /// Gives where its left end is.
    pub fn show(self, ui: &mut Ui, right: f32, line: f32, room: f32) -> f32 {
        if room < 28.0 {
            return right;
        }
        let words = match self {
            Self::Soon(seconds) => {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                format!("Cache ~{seconds}s left")
            }
            Self::Uncertain => "Cache uncertain".into(),
        };
        let hint = "Estimate from the last usage report. The next request may still hit or miss the cache.";
        let color = self.color();
        let text = sm(color).weight(500.0);
        let width = text.lay(ui.painter(), &words, 200.0).size().x + 36.0;
        let full = width <= room;
        let width = if full { width } else { 26.0 };
        let rect = Rect::from_min_size(pos2(right - width, line + 1.0), vec2(width, 26.0));
        ui.painter().rect_filled(rect, 13.0, tint(color, 0.12));
        icons::CLOCK.at(ui.painter(), rect.min + vec2(6.0, 6.0), 14.0, color);
        if full {
            text.at(ui.painter(), rect.min + vec2(26.0, 3.0), &words);
        }
        ui.interact(rect, ui.scope_id().with("cache"), Sense::hover()).hint(format!("{words}\n{hint}"));
        rect.left()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn use_reported_writes_and_only_supported_defaults() {
        let hit = json!({"cachedInputTokens": 10000});
        for model in ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna", "gpt-5.6"] {
            assert_eq!(minutes("codex", model, &hit), Some(30));
        }
        for model in ["gpt-daybreak-blue-latest", "gpt-daybreak-red-latest", "gpt-5.5"] {
            assert_eq!(minutes("codex", model, &hit), None);
        }
        assert_eq!(minutes("codex", "gpt-6.3-astra", &Value::Null), None);
        for model in ["gemini-4-carbon", "gemini-4-argon", "gemini-3.8-flash"] {
            assert_eq!(minutes("antigravity", model, &hit), None);
        }
        let model = "claude-opus-5-6";
        assert_eq!(minutes("claudeAgent", model, &hit), None);
        assert_eq!(minutes("claudeAgent", model, &json!({"cacheWrite1h": 42})), Some(60));
        let mixed = json!({"cacheWrite5m": 1, "cacheWrite1h": 5});
        assert_eq!(minutes("claudeAgent", model, &mixed), Some(5));
    }

    #[test]
    fn estimates_follow_the_usage_report_and_stop_on_model_change() {
        let mut thread: Thread = serde_json::from_value(json!({
            "status": "completed",
            "modelSelection": {"instanceId": "a", "model": "claude-sonnet-5-6"},
            "lastProviderUsage": {
                "driver": "claudeAgent", "instance": "a", "model": "claude-sonnet-5-6",
                "usage": {"cacheWrite5m": 5000, "updatedAt": "2026-01-01T00:00:00Z"}
            }
        }))
        .unwrap();
        let start = clock::parse("2026-01-01T00:00:00Z").unwrap();
        assert_eq!(warning(&thread, start + 239_999), None);
        assert_eq!(warning(&thread, start + 240_000), Some(Warning::Soon(60)));
        assert_eq!(warning(&thread, start + 300_000), Some(Warning::Uncertain));
        thread.model_selection.model = "claude-haiku-5-5".into();
        assert_eq!(warning(&thread, start + 300_000), None);
    }
}
