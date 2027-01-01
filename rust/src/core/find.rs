//! Ctrl+F in a thread: how often some words stand in it, and where. The app marks them in the
//! message, so a text is searched as it is shown, without the signs of Markdown.

use super::runs::text;
use crate::db::Failure;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

pub fn register(registry: &mut Registry) {
    let read = "orchestration:read";
    registry.method("orchestration.searchThread", read, |call| async move {
        find(&call).await
    });
    registry.method(
        "orchestration.searchThreadStream",
        read,
        |call| async move {
            match find(&call).await? {
                Ok(found) => {
                    call.reply.chunk(&found).await;
                    Ok(Ok("null".to_owned()))
                }
                Err(error) => Ok(Err(error)),
            }
        },
    );
}

async fn find(call: &Call) -> Outcome {
    let asked = call.payload.clone();
    let found = call.app.db.read(move |tx| search(tx, &asked)).await?;
    Ok(found.map(|found| found.to_string()).ok_or_else(|| {
        failed(json!({ "_tag": "OrchestrationV2SearchThreadError", "cause": "This thread is not there." }))
    }))
}

/// One message, plan or answered question.
struct Entry {
    id: String,
    run: Value,
    count: usize,
}

fn search(tx: &Connection, asked: &Value) -> Result<Option<Value>, Failure> {
    let words = fold(text(asked, "query"));
    let words = words.trim();
    let Some(parts) = chain(tx, text(asked, "threadId"))? else {
        return Ok(None);
    };
    let none = asked["noneSelectedLabel"]
        .as_str()
        .unwrap_or("None selected");
    let start = &asked["start"];
    let (mut entries, mut first) = (
        Vec::new(),
        start["occurrence"].as_u64().unwrap_or(0) as usize,
    );
    for (thread, until) in parts {
        for item in items(tx, &thread, until)? {
            let id = item["messageId"]
                .as_str()
                .or(item["id"].as_str())
                .unwrap_or_default();
            let shown = segments(&item, none);
            if start["entryId"] == id && start["near"].is_object() {
                first = nearest(&shown, words, &start["near"]);
            }
            let count = shown.iter().map(|text| text.matches(words).count()).sum();
            entries.push(Entry {
                id: id.to_owned(),
                run: item["runId"].clone(),
                count,
            });
        }
    }
    let sequence = crate::thread::snapshot_sequence(tx)?;
    Ok(Some(answer(&entries, asked, first, sequence)))
}

/// The thread and those it was forked from, the oldest first, each with its last run that shows.
pub fn chain(tx: &Connection, thread: &str) -> Result<Option<Vec<(String, i64)>>, Failure> {
    let (mut next, mut until, mut out) = (Some(thread.to_owned()), i64::MAX, Vec::new());
    while let Some(id) = next.take() {
        let known: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT json_extract(payload_json, '$.forkedFrom.threadId'), json_extract(payload_json, '$.forkedFrom.runId')
                 FROM orchestration_v2_projection_threads WHERE thread_id = ?1
                   AND (deleted_at IS NULL OR ?2)",
                params![id, !out.is_empty()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((source, run)) = known else {
            break;
        };
        out.push((id.clone(), until));
        let side: bool = tx.query_row(
            "SELECT coalesce(json_extract(payload_json, '$.lineage.sideChat'), 0)
             FROM orchestration_v2_projection_threads WHERE thread_id = ?1",
            [&id],
            |row| row.get(0),
        )?;
        if let (Some(source), Some(run), false) = (source, run, side) {
            until = tx
                .query_row(
                    "SELECT ordinal FROM orchestration_v2_projection_runs WHERE run_id = ?1",
                    [&run],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0);
            next = Some(source);
        }
    }
    out.reverse();
    Ok((!out.is_empty()).then_some(out))
}

pub fn items(tx: &Connection, thread: &str, until: i64) -> Result<Vec<Value>, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT i.payload_json FROM orchestration_v2_projection_turn_items i
         JOIN orchestration_v2_turn_item_positions p ON p.thread_id = i.thread_id AND p.turn_item_id = i.turn_item_id
         LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = i.run_id
         WHERE i.thread_id = ?1 AND i.type IN ('user_message', 'assistant_message', 'proposed_plan', 'user_input_request')
           AND coalesce(r.status, '') NOT IN ('queued', 'rolled_back') AND coalesce(r.ordinal, 0) <= ?2
         ORDER BY p.ordinal",
    )?;
    let rows = statement.query_map(params![thread, until], |row| row.get::<_, String>(0))?;
    let mut found = Vec::new();
    for row in rows {
        found.push(serde_json::from_str::<Value>(&row?)?);
    }
    // An answered card shows the answer, so its message does not count again.
    let answers: HashSet<String> = found
        .iter()
        .filter_map(|item| {
            Some(format!(
                "async-answer:{}",
                item["questionAnswer"]["requestId"].as_str()?
            ))
        })
        .collect();
    found.retain(|item| match text(item, "type") {
        "user_message" => !answers.contains(text(item, "messageId")),
        "user_input_request" => item["questionAnswer"].is_object(),
        _ => true,
    });
    Ok(found)
}

/// The parts of an entry as they are shown. A match never goes from one into the next.
fn segments(item: &Value, none: &str) -> Vec<String> {
    let parts = match text(item, "type") {
        "user_message" => vec![plain(text(item, "text"))],
        "proposed_plan" => markdown(text(item, "markdown")),
        "user_input_request" => {
            let answer = &item["questionAnswer"];
            let mut out = Vec::new();
            for question in item["questions"].as_array().into_iter().flatten() {
                let id = text(question, "id");
                out.push(text(question, "question").to_owned());
                out.push(match &answer["answers"][id] {
                    Value::String(said) => said.clone(),
                    Value::Array(all) if all.is_empty() => none.to_owned(),
                    Value::Array(all) => all
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => continue,
                });
            }
            out
        }
        _ => markdown(text(item, "text")),
    };
    parts
        .iter()
        .map(|part| fold(part))
        .filter(|part| !part.is_empty())
        .collect()
}

/// What a person wrote is shown as it is, but a thing that was added to it only by its name.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(link) = rest.find("](t3-context:") {
        let open = rest[..link].rfind('[').unwrap_or(0);
        out.push_str(rest[..open].trim_end_matches('!'));
        out.push_str(rest[open..link].trim_start_matches('['));
        rest = &rest[link..];
        rest = &rest[rest.find(')').map_or(rest.len(), |end| end + 1)..];
    }
    out + rest
}

fn markdown(source: &str) -> Vec<String> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let (mut out, mut now) = (Vec::new(), String::new());
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Text(text) | Event::Code(text) => now.push_str(&text),
            Event::SoftBreak | Event::HardBreak => now.push(' '),
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            )
            | Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {}
            Event::Start(_) | Event::End(_) | Event::Rule => out.push(std::mem::take(&mut now)),
            _ => {}
        }
    }
    out.push(now);
    out
}

/// Without capitals, curly quotes and more than one space, so that a person finds what they mean.
fn fold(text: &str) -> String {
    let lower = text.nfc().collect::<String>().to_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut space = false;
    for letter in lower.chars() {
        if letter.is_whitespace() {
            space = true;
            continue;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
        }
        out.push(match letter {
            'ς' => 'σ',
            '‘' | '’' => '\'',
            '“' | '”' => '"',
            other => other,
        });
    }
    if space {
        out.push(' ');
    }
    out
}

/// Of the places in one entry, the one whose surroundings are most like those of a search result.
fn nearest(shown: &[String], words: &str, near: &Value) -> usize {
    let letters = |text: &str| -> Vec<char> {
        text.chars()
            .filter(|letter| letter.is_alphanumeric())
            .collect()
    };
    let (before, after) = (
        letters(&fold(text(near, "before"))),
        letters(&fold(text(near, "after"))),
    );
    let (mut best, mut most, mut at) = (0, 0, 0);
    let whole = shown.join("\n");
    let mut base = 0;
    for part in shown {
        for (place, _) in part.match_indices(words) {
            let (left, right) = (
                letters(&whole[..base + place]),
                letters(&whole[base + place + words.len()..]),
            );
            let same = |one: &mut dyn Iterator<Item = (&char, &char)>| {
                one.take_while(|(a, b)| a == b).count()
            };
            let alike = same(&mut left.iter().rev().zip(before.iter().rev()))
                + same(&mut right.iter().zip(&after));
            if alike > most {
                (best, most) = (at, alike);
            }
            at += 1;
        }
        base += part.len() + 1;
    }
    best
}

fn answer(entries: &[Entry], asked: &Value, first: usize, sequence: i64) -> Value {
    let total: usize = entries.iter().map(|entry| entry.count).sum();
    let mut wanted = asked["index"].as_u64().unwrap_or(0) as usize;
    let fixed = asked["index"].is_u64();
    if let Some(place) = entries
        .iter()
        .position(|entry| !fixed && asked["start"]["entryId"] == entry.id.as_str())
    {
        let ahead: usize = entries[..place].iter().map(|entry| entry.count).sum();
        wanted = ahead + first.min(entries[place].count);
        if wanted >= total {
            wanted = 0;
        }
    }
    let active = if !fixed && total > 0 {
        let offset = asked["offset"].as_i64().unwrap_or(0);
        (wanted as i64 + offset).rem_euclid(total as i64) as usize
    } else {
        wanted.min(total.saturating_sub(1))
    };
    let (mut places, mut found, mut at) = (Vec::new(), None, 0);
    for entry in entries.iter().filter(|entry| entry.count > 0) {
        if (at..at + entry.count).contains(&active) {
            let place =
                json!({ "entryId": entry.id, "runId": entry.run, "occurrence": active - at });
            found = Some((places.len(), place));
        }
        places.push(json!({ "entryId": entry.id, "runId": entry.run, "count": entry.count, "startIndex": at }));
        at += entry.count;
    }
    // The entries around the one that is shown, for the marks at the side.
    let navigation: Vec<Value> = match &found {
        Some((here, _)) if places.len() > 17 => (0..17)
            .map(|step| places[(here + step + places.len() - 8) % places.len()].clone())
            .collect(),
        _ => places,
    };
    json!({
        "snapshotSequence": sequence, "totalMatches": total, "activeIndex": active,
        "navigation": navigation, "match": found.map(|(_, place)| place),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_what_is_shown() {
        let item = json!({ "type": "assistant_message", "text": "# The *big* Title\n\nSee [the docs](https://x.y/big) and `big code`.\n\n- one\n- “two”\n\n```js\nbig();\n```\n" });
        let shown = segments(&item, "");
        assert_eq!(
            shown,
            [
                "the big title",
                "see the docs and big code.",
                "one",
                "\"two\"",
                "big(); "
            ]
        );
        let said = json!({ "type": "user_message", "text": "Look at [a.txt](t3-context://v1/file/x1) now" });
        assert_eq!(segments(&said, ""), ["look at a.txt now"]);
    }

    #[test]
    fn goes_round_and_starts_where_asked() {
        let entry = |id: &str, count| Entry {
            id: id.to_owned(),
            run: json!("r"),
            count,
        };
        let entries = [entry("a", 2), entry("b", 0), entry("c", 1)];
        let at = |asked: Value| {
            let found = answer(&entries, &asked, 0, 1);
            (
                found["activeIndex"].as_u64().unwrap(),
                found["match"]["entryId"].as_str().map(str::to_owned),
            )
        };
        assert_eq!(at(json!({})), (0, Some("a".into())));
        assert_eq!(
            at(json!({ "start": { "entryId": "c" }, "offset": 1 })),
            (0, Some("a".into()))
        );
        assert_eq!(
            at(json!({ "start": { "entryId": "b" } })),
            (2, Some("c".into()))
        );
        assert_eq!(at(json!({ "offset": -1 })), (2, Some("c".into())));
        assert_eq!(at(json!({ "index": 9 })), (2, Some("c".into())));
        assert_eq!(answer(&[], &json!({}), 0, 1)["match"], Value::Null);
    }
}
