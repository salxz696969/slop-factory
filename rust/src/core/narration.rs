//! Lines for live talk. The window sends short notes on what the agent of the open chat did
//! (`rust-ui/src/talk.rs`), and the model for small texts makes one sentence of them that can be
//! said. Nothing is stored.

use super::titles::{shorten, small_text, small_text_has_room};
use crate::App;
use crate::registry::{Call, Outcome, Registry};
use serde_json::{Value, json};
use std::time::Duration;

/// The window no longer wants a line after this.
const LIMIT: Duration = Duration::from_secs(30);
const MOST_REQUEST: usize = 600;
const MOST_NOTES: usize = 4_000;
/// How many of the lines before it the model gets.
const LINES_BEFORE: usize = 5;
/// Twice what is asked for. A model that writes more did not make a line.
const MOST_WORDS: usize = 60;

const CALM: &str = "\
- One sentence, under 20 words. Talk like a calm coworker at the next desk: contractions and everyday words.
";
const CONVERSATIONAL: &str = "\
- One or two short sentences, under 35 words together. Talk like a friendly coworker who thinks out loud next to the \
user: contractions, everyday words, and a small reaction where it fits, such as \"okay\", \"hm\" or \"huh\".
- Pick up from what was already said, so that it sounds like one talk and not like separate reports. Begin \
differently each time.
- Say why you do something when the notes tell it.
";

const ENDING: &str = "\
- The agent is done with its turn and the notes are its whole reply. Sum up the result in one or two \
sentences, under 40 words. Say what is still open, and what it asks the user if it asks something.
";

pub fn register(registry: &mut Registry) {
    registry.method("slop.sayLine", "orchestration:operate", |call| async move {
        say(call).await
    });
    registry.method("slop.liveTalk", "orchestration:read", |call| async move {
        let settings = call.app.settings.get();
        let voice = settings["liveTalkVoice"].as_str().unwrap_or("azelma");
        let tone = tone(&settings);
        Ok(Ok(
            json!({ "mode": mode(&call.app), "voice": voice, "tone": tone }).to_string(),
        ))
    });
}

/// `off`, `matters` or `live`, as the window understands the setting.
pub fn mode(app: &App) -> &'static str {
    match app.settings.get()["liveTalk"].as_str() {
        Some("matters") => "matters",
        Some("live") => "live",
        _ => "off",
    }
}

/// `calm` or `conversational`.
fn tone(settings: &Value) -> &'static str {
    match settings["liveTalkTone"].as_str() {
        Some("calm") => "calm",
        _ => "conversational",
    }
}

async fn say(call: Call) -> Outcome {
    let line = line(&call.app, &call.payload).await;
    Ok(Ok(json!({ "line": line }).to_string()))
}

async fn line(app: &App, payload: &Value) -> Option<String> {
    // What is left of the plan is for the work itself.
    if payload["notes"].as_str()?.trim().is_empty() || !small_text_has_room(app) {
        return None;
    }
    let schema = json!({
        "type": "object", "additionalProperties": false, "required": ["line"],
        "properties": { "line": { "type": "string" } },
    });
    let prompt = prompt(payload, tone(&app.settings.get()));
    let asking = small_text(app, &Value::Null, &prompt, &schema, "live_talk");
    match tokio::time::timeout(LIMIT, asking).await {
        Ok(Ok(made)) => tidy(made["line"].as_str()?),
        // The reason can repeat what the thread is about.
        _ => {
            eprintln!("a model could not make a line for live talk");
            None
        }
    }
}

fn prompt(payload: &Value, tone: &str) -> String {
    let said: Vec<_> = payload["said"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let said = said[said.len().saturating_sub(LINES_BEFORE)..].join("\n");
    let text = |name: &str| payload[name].as_str().unwrap_or_default().trim();
    format!(
        include_str!("narration.txt"),
        tone = if tone == "calm" { CALM } else { CONVERSATIONAL },
        ending = if payload["finished"] == true {
            ENDING
        } else {
            ""
        },
        request = shorten(text("request"), MOST_REQUEST),
        said = if said.is_empty() { "(nothing)" } else { &said },
        notes = shorten(text("notes"), MOST_NOTES),
    )
}

fn tidy(line: &str) -> Option<String> {
    let words: Vec<_> = line.split_whitespace().collect();
    (1..=MOST_WORDS)
        .contains(&words.len())
        .then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_one_short_text() {
        assert_eq!(
            tidy(" The tests\n still fail. ").as_deref(),
            Some("The tests still fail.")
        );
        assert_eq!(
            (tidy(" "), tidy(&"word ".repeat(MOST_WORDS + 1))),
            (None, None)
        );
    }

    #[test]
    fn only_the_end_is_summed_up() {
        let mut payload = json!({ "request": "Fix it", "said": ["One."], "notes": "Started: {a}" });
        let while_working = prompt(&payload, "calm");
        assert!(while_working.contains("One.") && while_working.contains("Started: {a}"));
        assert!(!while_working.contains("Sum up"));
        payload["finished"] = json!(true);
        assert!(prompt(&payload, "calm").contains("Sum up"));
    }

    #[test]
    fn the_tone_changes_how_it_talks() {
        let payload = json!({ "request": "Fix it", "notes": "Started: a test" });
        let settings = [
            json!({ "liveTalkTone": "calm" }),
            json!({ "liveTalkTone": "conversational" }),
            json!({}),
        ];
        let [calm, talks, usual] = settings.map(|settings| prompt(&payload, tone(&settings)));
        assert!(calm.contains("calm coworker") && !calm.contains("thinks out loud"));
        assert!(talks.contains("thinks out loud") && talks == usual);
    }
}
