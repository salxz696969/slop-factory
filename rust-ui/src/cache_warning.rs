//! Idle reminders only. The provider may reuse the prompt for a shorter or longer time.

use crate::app::App;
use crate::model::Thread;
use crate::theme::{ERROR_TEXT, MUTED, WARNING_TEXT, icons, sm, tint};
use eframe::egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warning {
    Soon(i64),
    AtRisk,
    Unknown(i64),
}

fn warning(driver: &str, model: &str, idle: i64) -> Option<Warning> {
    if idle < 240_000 {
        return None;
    }
    if model.to_ascii_lowercase().contains("gemini") || driver == "gemini" {
        return Some(Warning::Unknown(idle / 60_000));
    }
    if !matches!(driver, "claudeAgent" | "codex") {
        return None;
    }
    Some(if idle < 300_000 { Warning::Soon(300 - idle / 1000) } else { Warning::AtRisk })
}

impl App {
    pub fn cache_warning(&self, thread: &Thread) -> Option<Warning> {
        let done = thread.latest_run_completed_at?;
        if thread.is_running() || thread.status == "failed" {
            return None;
        }
        let id = &thread.provider_instance_id;
        let driver = self.config.provider(id).and_then(|provider| provider["driver"].as_str()).unwrap_or(id);
        warning(driver, &thread.model_selection.model, self.now.saturating_sub(done))
    }
}

impl Warning {
    pub fn color(self) -> Color32 {
        match self {
            Self::Soon(_) => WARNING_TEXT,
            Self::AtRisk => ERROR_TEXT,
            Self::Unknown(_) => MUTED,
        }
    }

    pub fn show(self, ui: &mut Ui, right: f32, line: f32, room: f32) {
        if room < 28.0 {
            return;
        }
        let (words, hint) = match self {
            Self::Soon(seconds) => {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                let words = format!("Cache ~{}:{:02} left", seconds / 60, seconds % 60);
                (words, "Estimated time to five minutes since the reply ended. The cache may expire earlier or later.")
            }
            Self::AtRisk => ("Cache at risk".to_owned(), "Idle for at least five minutes. Cache reuse is uncertain."),
            Self::Unknown(minutes) => {
                let idle = if minutes < 60 { format!("{minutes}m") } else { format!("{}h", minutes / 60) };
                (format!("Cache ?  Idle {idle}"), "Gemini cache expiry is unknown. Time since the reply ended.")
            }
        };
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
        ui.interact(rect, ui.scope_id().with("cache"), Sense::hover()).on_hover_text(format!("{words}\n{hint}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_warn_after_four_idle_minutes() {
        for driver in ["claudeAgent", "codex"] {
            assert_eq!(warning(driver, "", 239_999), None);
            assert_eq!(warning(driver, "", 240_000), Some(Warning::Soon(60)));
            assert_eq!(warning(driver, "", 299_999), Some(Warning::Soon(1)));
            assert_eq!(warning(driver, "", 300_000), Some(Warning::AtRisk));
        }
        assert_eq!(warning("antigravity", "Gemini Flash", 239_999), None);
        assert_eq!(warning("antigravity", "Gemini Flash", 300_000), Some(Warning::Unknown(5)));
        assert_eq!(warning("other", "", 300_000), None);
    }
}
