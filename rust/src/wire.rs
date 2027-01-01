//! Shapes stored records for the client as `WireProjection.ts` does. A record is stored as the
//! JSON the client gets, so most pass through untouched and the rest lose or gain a few fields.

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::fmt::Write;

const MAX_INPUT_BYTES: usize = 16_384;

/// An object's fields in order, each value still as the text it was stored as.
pub struct Fields<'a>(pub Vec<(&'a str, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldsVisitor;
        impl<'de> Visitor<'de> for FieldsVisitor {
            type Value = Fields<'de>;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::with_capacity(map.size_hint().unwrap_or(24));
                while let Some(entry) = map.next_entry()? {
                    fields.push(entry);
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(FieldsVisitor)
    }
}

impl<'a> Fields<'a> {
    pub fn parse(json: &'a str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn raw(&self, name: &str) -> Option<&'a str> {
        let field = self.0.iter().find(|(key, _)| *key == name)?;
        Some(field.1.get())
    }

    /// A string field without escapes, which every id, status and time is.
    pub fn text(&self, name: &str) -> Option<&'a str> {
        self.raw(name)?.strip_prefix('"')?.strip_suffix('"')
    }

    /// The object again, without some fields and with others added at the end.
    pub fn rebuild(&self, without: &[&str], added: &[(&str, &str)]) -> String {
        let size: usize = self
            .0
            .iter()
            .map(|(key, value)| key.len() + value.get().len() + 4)
            .sum();
        let mut out = String::with_capacity(size + 64);
        out.push('{');
        let kept = self
            .0
            .iter()
            .filter(|(key, _)| !without.contains(key) && !added.iter().any(|(name, _)| name == key))
            .map(|(key, value)| (*key, value.get()));
        for (key, value) in kept.chain(added.iter().copied()) {
            if out.len() > 1 {
                out.push(',');
            }
            let _ = write!(out, "\"{key}\":{value}");
        }
        out.push('}');
        out
    }
}

/// Whether a value, still as JSON, says nothing: null, a blank string, or an empty list or object.
fn is_blank(raw: &str) -> bool {
    match raw.as_bytes().first() {
        Some(b'"') => {
            let mut rest = raw[1..raw.len() - 1].chars();
            while let Some(character) = rest.next() {
                let blank = match character {
                    '\\' => matches!(rest.next(), Some('n' | 'r' | 't' | 'f')),
                    other => other.is_whitespace(),
                };
                if !blank {
                    return false;
                }
            }
            true
        }
        Some(b'n') => true,
        Some(b'[' | b'{') => raw[1..raw.len() - 1].trim().is_empty(),
        _ => false,
    }
}

/// Large tool input becomes its first line, as text nobody reads in full in the timeline.
fn summarize(raw: &str) -> String {
    let source = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned());
    let line = source
        .trim_start()
        .lines()
        .next()
        .unwrap_or("Large tool output");
    let mut words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 160 {
        words = words
            .chars()
            .take(159)
            .collect::<String>()
            .trim_end()
            .to_owned()
            + "…";
    }
    serde_json::json!({ "summary": words, "truncated": true }).to_string()
}

/// A turn item as the timeline gets it: without tool output, which the client asks for on demand.
pub fn turn_item(kind: &str, json: String) -> Result<String, serde_json::Error> {
    if !matches!(
        kind,
        "command_execution" | "file_change" | "dynamic_tool" | "handoff"
    ) {
        return Ok(json);
    }
    let fields = Fields::parse(&json)?;
    let mut added: Vec<(&str, &str)> = Vec::new();
    let (summary, pictures);
    let without: &[&str] = match kind {
        "command_execution" => {
            if fields.raw("exitCode").is_some_and(|code| code != "0") {
                added.push(("outputIndicatesFailure", "true"));
            }
            if fields.raw("savedOutputPath").is_some()
                || fields.raw("output").is_some_and(|output| !is_blank(output))
            {
                added.push(("outputOmitted", "true"));
            }
            &["output", "savedOutputPath"]
        }
        "file_change" if fields.text("status") == Some("failed") => &["oldStr", "newStr"],
        "file_change" => &["diffStr", "oldStr", "newStr"],
        "dynamic_tool" => {
            if let Some(input) = fields
                .raw("input")
                .filter(|raw| raw.len() > MAX_INPUT_BYTES)
            {
                summary = summarize(input);
                added.push(("input", &summary));
            }
            if fields.raw("outputExpired") == Some("true")
                || fields.raw("output").is_some_and(|output| !is_blank(output))
            {
                added.push(("outputOmitted", "true"));
            }
            let count = fields
                .raw("output")
                .map_or(0, crate::assets::count_pictures);
            if count > 0 {
                pictures = count.to_string();
                added.push(("outputPictures", &pictures));
            }
            &["output"]
        }
        _ => &["summary"],
    };
    Ok(fields.rebuild(without, &added))
}

/// The summary text of a handoff stays on the server; the timeline only shows that it happened.
pub fn context_handoff(json: &str) -> Result<String, serde_json::Error> {
    let fields = Fields::parse(json)?;
    let delivery = match fields.raw("delivery") {
        Some(raw) => {
            let delivery = Fields::parse(raw)?;
            // The app refuses the whole update when the list is not there.
            let kept: Vec<_> = ["nativeThreadId", "status"]
                .iter()
                .filter_map(|name| Some((*name, delivery.raw(name)?)))
                .chain([("itemIds", "[]")])
                .collect();
            Some(Fields(Vec::new()).rebuild(&[], &kept))
        }
        None => None,
    };
    let mut added = vec![("summaryText", "\"\"")];
    if let Some(delivery) = &delivery {
        added.push(("delivery", delivery));
    }
    Ok(fields.rebuild(&["history", "bodyOmitted", "delivery"], &added))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handoff_keeps_what_the_app_needs() {
        let stored = r#"{"id":"a","summaryText":"long","history":{},"delivery":{"nativeThreadId":"n","status":"inline","itemIds":["b"]}}"#;
        let sent: serde_json::Value =
            serde_json::from_str(&context_handoff(stored).unwrap()).unwrap();
        let delivery =
            serde_json::json!({ "nativeThreadId": "n", "status": "inline", "itemIds": [] });
        assert_eq!(
            sent,
            serde_json::json!({ "id": "a", "summaryText": "", "delivery": delivery })
        );
    }

    #[test]
    fn leaves_tool_output_out_and_says_so() {
        let item = |kind, json: &str| turn_item(kind, json.to_owned()).unwrap();
        assert_eq!(
            item(
                "command_execution",
                r#"{"id":"a","output":"x","exitCode":1}"#
            ),
            r#"{"id":"a","exitCode":1,"outputIndicatesFailure":true,"outputOmitted":true}"#
        );
        assert_eq!(
            item(
                "command_execution",
                r#"{"id":"a","output":" \n","exitCode":0}"#
            ),
            r#"{"id":"a","exitCode":0}"#
        );
        assert_eq!(
            item(
                "file_change",
                r#"{"status":"completed","diffStr":"secret"}"#
            ),
            r#"{"status":"completed"}"#
        );
        assert_eq!(
            item(
                "dynamic_tool",
                r#"{"input":{"a":1},"output":{"b":"secret"}}"#
            ),
            r#"{"input":{"a":1},"outputOmitted":true}"#
        );
        // How many pictures there are is said, so that they can be asked for one by one.
        assert_eq!(
            item(
                "dynamic_tool",
                r#"{"toolName":"Read","output":{"type":"image","file":{"base64":"AAAA","type":"image/png"}}}"#
            ),
            r#"{"toolName":"Read","outputOmitted":true,"outputPictures":1}"#
        );
        let kept = r#"{"text":"with \"quotes\" and {braces}"}"#;
        assert_eq!(item("assistant_message", kept), kept);
    }
}
