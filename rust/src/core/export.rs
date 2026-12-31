//! A chat as one text in Markdown, to keep or to send to someone.

use super::find::{chain, items, plain};
use super::runs::text;
use crate::db::Failure;
use crate::registry::Registry;
use crate::rpc::failed;
use rusqlite::Connection;
use serde_json::{Value, json};

pub fn register(registry: &mut Registry) {
    registry.method("thread.export", "orchestration:read", |call| async move {
        let id = call.text("threadId");
        let found = call.app.db.read(move |tx| written(tx, &id)).await?;
        Ok(found.map(|found| found.to_string()).ok_or_else(|| {
            failed(json!({ "_tag": "ThreadExportError", "message": "This chat is not there." }))
        }))
    });
}

fn written(tx: &Connection, id: &str) -> Result<Option<Value>, Failure> {
    let Some(parts) = chain(tx, id)? else {
        return Ok(None);
    };
    let title: String = tx.query_row(
        "SELECT coalesce(json_extract(payload_json, '$.title'), '')
         FROM orchestration_v2_projection_threads WHERE thread_id = ?1",
        [id],
        |row| row.get(0),
    )?;
    let mut said = Vec::new();
    for (thread, until) in parts {
        said.extend(items(tx, &thread, until)?);
    }
    Ok(Some(
        json!({ "name": file_name(&title), "text": document(&title, &said) }),
    ))
}

fn document(title: &str, items: &[Value]) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = format!("# {}\n", if title.is_empty() { "Chat" } else { &title });
    let mut last = "";
    for item in items {
        let (who, words) = match text(item, "type") {
            "user_message" => ("You", with_files(item)),
            "proposed_plan" => ("Agent", text(item, "markdown").to_owned()),
            "user_input_request" => ("Agent", answered(item)),
            _ => ("Agent", text(item, "text").to_owned()),
        };
        if words.trim().is_empty() {
            continue;
        }
        if who != last || who == "You" {
            out.push_str(&format!("\n## {who}\n"));
        }
        last = who;
        out.push_str(&format!("\n{}\n", words.trim()));
    }
    out
}

fn with_files(item: &Value) -> String {
    let mut words = plain(text(item, "text"));
    let files = item["attachments"].as_array().into_iter().flatten();
    for name in files.filter_map(|file| file["name"].as_str()) {
        words.push_str(&format!("\n\n*{name}*"));
    }
    words
}

/// The questions of the agent, each with what was chosen.
fn answered(item: &Value) -> String {
    let answers = &item["questionAnswer"]["answers"];
    let mut out = String::new();
    for question in item["questions"].as_array().into_iter().flatten() {
        let answer = match &answers[text(question, "id")] {
            Value::String(said) => said.clone(),
            Value::Array(all) => {
                let all: Vec<_> = all.iter().filter_map(Value::as_str).collect();
                all.join(", ")
            }
            _ => String::new(),
        };
        let question = text(question, "question");
        out.push_str(&format!("**{question}**\n\n> {answer}\n\n"));
    }
    out
}

/// The title as a file can be called on every system.
fn file_name(title: &str) -> String {
    let plain: String = title
        .chars()
        .map(|letter| {
            let fits = !letter.is_control() && !"/\\:*?\"<>|".contains(letter);
            if fits { letter } else { ' ' }
        })
        .collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(80).collect();
    let short = short.trim_matches(['.', ' ']);
    format!("{}.md", if short.is_empty() { "Chat" } else { short })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_reads_as_a_document() {
        let items = [
            json!({ "type": "user_message", "text": "Look at [a.txt](t3-context://v1/file/x1)", "attachments": [{ "name": "b.png" }] }),
            json!({ "type": "assistant_message", "text": "I look." }),
            json!({ "type": "assistant_message", "text": "" }),
            json!({ "type": "user_input_request", "questions": [{ "id": "q", "question": "Which?" }],
                "questionAnswer": { "answers": { "q": ["red", "blue"] } } }),
        ];
        assert_eq!(
            document("The  cart", &items),
            "# The cart\n\n## You\n\nLook at a.txt\n\n*b.png*\n\n## Agent\n\nI look.\n\n**Which?**\n\n> red, blue\n"
        );
    }

    #[test]
    fn the_title_becomes_the_name_of_a_file() {
        assert_eq!(file_name("Fix a/b: \"now\"?"), "Fix a b now.md");
        assert_eq!(file_name(" .. "), "Chat.md");
        assert_eq!(file_name(&"é".repeat(200)).chars().count(), 83);
    }
}
