//! Checks what an agent passes to a tool against the schema it was shown, and names the first
//! mistake in the words of the original.

use serde_json::Value;

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn is(value: &Value, name: &str) -> bool {
    match name {
        "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        name => type_of(value) == name,
    }
}

/// The types a schema takes, as the original writes them.
fn expected(schema: &Value) -> String {
    let names: Vec<String> = match (&schema["type"], schema["enum"].as_array()) {
        (_, Some(values)) => values.iter().map(Value::to_string).collect(),
        (Value::String(name), _) => vec![name.replace("integer", "number")],
        (Value::Array(names), _) => names
            .iter()
            .filter_map(Value::as_str)
            .map(|name| name.replace("integer", "number"))
            .collect(),
        _ => schema["anyOf"]
            .as_array()
            .into_iter()
            .flatten()
            .map(expected)
            .collect(),
    };
    names.join(" | ")
}

struct Mistake {
    path: Vec<String>,
    text: String,
}

fn mistake(path: &[String], text: impl Into<String>) -> Result<(), Mistake> {
    Err(Mistake {
        path: path.to_vec(),
        text: text.into(),
    })
}

fn check(root: &Value, schema: &Value, value: &Value, path: &[String]) -> Result<(), Mistake> {
    if let Some(name) = schema["$ref"].as_str() {
        let target = name
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer));
        return match target {
            Some(target) => check(root, target, value, path),
            None => mistake(path, "Unknown reference"),
        };
    }
    for part in schema["allOf"].as_array().into_iter().flatten() {
        check(root, part, value, path)?;
    }
    if let Some(choices) = schema["anyOf"].as_array().or(schema["oneOf"].as_array()) {
        let mut first = None;
        for choice in choices {
            match check(root, choice, value, path) {
                Ok(()) => return Ok(()),
                // The choice that got furthest says best what is wrong.
                Err(found) => {
                    let further = |best: &Mistake| found.path.len() > best.path.len();
                    if first.as_ref().is_none_or(further) {
                        first = Some(found);
                    }
                }
            }
        }
        return match first {
            Some(found) if found.path.len() > path.len() => Err(found),
            _ => mistake(path, format!("Expected {}", expected(schema))),
        };
    }
    let fits = match &schema["type"] {
        Value::String(name) => is(value, name),
        Value::Array(names) => names
            .iter()
            .filter_map(Value::as_str)
            .any(|name| is(value, name)),
        _ => true,
    };
    let listed = schema["enum"]
        .as_array()
        .is_none_or(|values| values.contains(value));
    let constant = schema.get("const").is_none_or(|only| only == value);
    if !fits && value.is_number() && is(value, "number") && expected(schema).contains("number") {
        return mistake(path, "Expected an integer");
    }
    if !fits || !listed || !constant {
        return mistake(path, format!("Expected {}", expected(schema)));
    }
    match value {
        Value::Object(fields) => {
            for name in schema["required"].as_array().into_iter().flatten() {
                let name = name.as_str().unwrap_or_default();
                if !fields.contains_key(name) {
                    let mut path = path.to_vec();
                    path.push(name.to_owned());
                    return mistake(&path, "Missing key");
                }
            }
            for (name, field) in fields {
                let Some(field_schema) = schema["properties"].get(name) else {
                    continue;
                };
                let required = schema["required"].as_array();
                let required = required.is_some_and(|names| names.contains(&name.as_str().into()));
                // An agent may write null for what it leaves out.
                if !required && field.is_null() {
                    continue;
                }
                let mut path = path.to_vec();
                path.push(name.clone());
                check(root, field_schema, field, &path).map_err(|mut found| {
                    if !required
                        && found.path.len() == path.len()
                        && found.text.starts_with("Expected ")
                        && !found.text.starts_with("Expected a")
                    {
                        found.text += " | null";
                    }
                    found
                })?;
            }
        }
        Value::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                let mut path = path.to_vec();
                path.push(at.to_string());
                check(root, &schema["items"], item, &path)?;
            }
            let count = items.len() as u64;
            if schema["minItems"]
                .as_u64()
                .is_some_and(|least| count < least)
                || schema["maxItems"].as_u64().is_some_and(|most| count > most)
            {
                return mistake(path, "Expected another number of items");
            }
        }
        Value::Number(number) => {
            let number = number.as_f64().unwrap_or_default();
            if let Some(least) = schema["minimum"].as_f64().filter(|least| number < *least) {
                let text = format!("Expected a value greater than or equal to {least}");
                return mistake(path, text);
            }
            if let Some(most) = schema["maximum"].as_f64().filter(|most| number > *most) {
                let text = format!("Expected a value less than or equal to {most}");
                return mistake(path, text);
            }
        }
        Value::String(text) => {
            let count = text.encode_utf16().count() as u64;
            if let Some(least) = schema["minLength"].as_u64().filter(|least| count < *least) {
                let text = format!("Expected a value with a length of at least {least}");
                return mistake(path, text);
            }
            if let Some(most) = schema["maxLength"].as_u64().filter(|most| count > *most) {
                let text = format!("Expected a value with a length of at most {most}");
                return mistake(path, text);
            }
        }
        _ => {}
    }
    Ok(())
}

/// `Err` with the message for the agent.
pub fn validate(schema: &Value, arguments: &Value) -> Result<(), String> {
    const NAMED: usize = 5;
    let properties = schema["properties"].as_object();
    let accepted: Vec<&str> = properties
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
        .collect();
    let unknown: Vec<String> = arguments
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name)
        .filter(|name| !accepted.contains(&name.as_str()))
        .map(|name| match name.char_indices().nth(64) {
            Some((end, _)) => Value::from(format!("{}…", &name[..end])).to_string(),
            None => Value::from(name.as_str()).to_string(),
        })
        .collect();
    if !unknown.is_empty() {
        let more = match unknown.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let accepted = match accepted.is_empty() {
            true => "none".to_owned(),
            false => accepted.join(", "),
        };
        return Err(format!(
            "Unknown argument{} {}{more}. Accepted arguments: {accepted}.",
            if unknown.len() == 1 { "" } else { "s" },
            unknown[..unknown.len().min(NAMED)].join(", "),
        ));
    }
    check(schema, schema, arguments, &[]).map_err(|found| {
        let path: String = found
            .path
            .iter()
            .map(|part| match part.parse::<usize>() {
                Ok(at) => format!("[{at}]"),
                Err(_) => format!("[{}]", Value::from(part.as_str())),
            })
            .collect();
        match path.is_empty() {
            true => found.text,
            false => format!("{}\n  at {path}", found.text),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::validate;
    use serde_json::json;

    #[test]
    fn says_what_is_wrong_as_the_original_does() {
        let schema = json!({
            "type": "object",
            "properties": {
                "threadId": { "type": "string", "minLength": 1 },
                "limit": { "type": "integer", "minimum": 1 },
                "mode": { "type": "string", "enum": ["a", "b"] },
                "list": { "type": "array", "items": { "type": "string" } },
            },
            "required": ["threadId"],
        });
        let wrong = |arguments| validate(&schema, &arguments).unwrap_err();
        assert_eq!(
            validate(&schema, &json!({ "threadId": "t", "limit": null })),
            Ok(())
        );
        assert_eq!(wrong(json!({})), "Missing key\n  at [\"threadId\"]");
        assert_eq!(
            wrong(json!({ "threadId": 5 })),
            "Expected string\n  at [\"threadId\"]"
        );
        assert_eq!(
            wrong(json!({ "threadId": null })),
            "Expected string\n  at [\"threadId\"]"
        );
        assert_eq!(
            wrong(json!({ "threadId": "t", "limit": "x" })),
            "Expected number | null\n  at [\"limit\"]"
        );
        assert_eq!(
            wrong(json!({ "threadId": "t", "limit": 0 })),
            "Expected a value greater than or equal to 1\n  at [\"limit\"]"
        );
        assert_eq!(
            wrong(json!({ "threadId": "t", "list": ["a", 1] })),
            "Expected string\n  at [\"list\"][1]"
        );
        assert_eq!(
            wrong(json!({ "threadId": "t", "foo": 1, "bar": 2 })),
            "Unknown arguments \"foo\", \"bar\". Accepted arguments: threadId, limit, mode, list."
        );
    }
}
