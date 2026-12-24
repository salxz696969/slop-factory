//! The person's own shortcuts from `keybindings.json`, in the form that the app works with. As
//! `packages/shared/src/keybindings.ts` reads them; the app adds the usual ones for the rest.

use crate::App;
use crate::config::ConfigParts;
use crate::settings::lenient;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// More rules than this are not kept, and no condition is nested deeper.
const MOST: usize = 256;
const DEEPEST: usize = 64;

pub fn register(config: &mut ConfigParts) {
    config.add(|app, _, config| {
        let (rules, issues) = read(&app.identity.data_dir);
        config["keybindings"] = rules;
        config["issues"] = issues;
    });
}

/// Tells the open windows when the file changes.
pub async fn follow(app: App) {
    let folder = app.identity.data_dir.clone();
    let stamp = || {
        let file = std::fs::metadata(folder.join("keybindings.json")).ok()?;
        Some((file.modified().ok()?, file.len()))
    };
    let mut last = stamp();
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let now = stamp();
        if now != last {
            last = now;
            let (rules, issues) = read(&folder);
            app.config.send(&json!({
                "version": 1, "type": "keybindingsUpdated",
                "payload": { "keybindings": rules, "issues": issues, "overridesOnly": true },
            }));
        }
    }
}

/// The rules and what is wrong in the file.
fn read(folder: &Path) -> (Value, Value) {
    let Ok(text) = std::fs::read_to_string(folder.join("keybindings.json")) else {
        return (json!([]), json!([]));
    };
    let Some(Value::Array(entries)) = lenient(&text) else {
        let issue =
            json!({ "kind": "keybindings.malformed-config", "message": "expected JSON array" });
        return (json!([]), json!([issue]));
    };
    let (mut rules, mut issues) = (Vec::new(), Vec::new());
    for (index, entry) in entries.iter().enumerate() {
        match rule(entry) {
            Some(rule) => rules.push(rule),
            None => issues.push(json!({
                "kind": "keybindings.invalid-entry", "index": index, "message": "Invalid keybinding rule",
            })),
        }
    }
    let too_many = rules.len().saturating_sub(MOST);
    rules.drain(..too_many);
    (rules.into(), issues.into())
}

fn rule(entry: &Value) -> Option<Value> {
    let mut out = json!({
        "command": entry["command"].as_str()?,
        "shortcut": shortcut(entry["key"].as_str().filter(|key| key.len() <= 64)?)?,
    });
    if !entry["when"].is_null() {
        out["whenAst"] = condition(entry["when"].as_str().filter(|when| when.len() <= 256)?)?;
    }
    Some(out)
}

fn shortcut(text: &str) -> Option<Value> {
    let text = text.to_lowercase();
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let all = parts.len();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    // "ctrl++" is the plus key.
    match all - parts.len() {
        0 => {}
        2 => parts.push("+"),
        _ => return None,
    }
    let mut key = None;
    let [mut meta, mut ctrl, mut shift, mut alt, mut main] = [false; 5];
    for part in parts {
        match part {
            "" => return None,
            "cmd" | "meta" => meta = true,
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" => alt = true,
            "mod" => main = true,
            _ if key.is_some() || part.contains(char::is_whitespace) => return None,
            "space" => key = Some(" "),
            "esc" => key = Some("escape"),
            other => key = Some(other),
        }
    }
    Some(json!({
        "key": key?, "metaKey": meta, "ctrlKey": ctrl, "shiftKey": shift, "altKey": alt, "modKey": main,
    }))
}

/// Reads such as `chatFocus && !(terminalFocus || isMac)`.
fn condition(text: &str) -> Option<Value> {
    let mut rest = text;
    let tree = either(&mut rest, 0)?;
    rest.trim_start().is_empty().then_some(tree)
}

fn took(rest: &mut &str, sign: &str) -> bool {
    let after = rest.trim_start().strip_prefix(sign);
    if let Some(after) = after {
        *rest = after;
    }
    after.is_some()
}

fn either(rest: &mut &str, depth: usize) -> Option<Value> {
    let mut left = both(rest, depth)?;
    while took(rest, "||") {
        left = json!({ "type": "or", "left": left, "right": both(rest, depth)? });
    }
    Some(left)
}

fn both(rest: &mut &str, depth: usize) -> Option<Value> {
    let mut left = one(rest, depth)?;
    while took(rest, "&&") {
        left = json!({ "type": "and", "left": left, "right": one(rest, depth)? });
    }
    Some(left)
}

fn one(rest: &mut &str, depth: usize) -> Option<Value> {
    if depth > DEEPEST {
        return None;
    }
    if took(rest, "!") {
        return Some(json!({ "type": "not", "node": one(rest, depth + 1)? }));
    }
    if took(rest, "(") {
        let inside = either(rest, depth + 1)?;
        return took(rest, ")").then_some(inside);
    }
    let text = rest.trim_start();
    let end = text
        .find(|letter: char| !(letter.is_ascii_alphanumeric() || "_.-".contains(letter)))
        .unwrap_or(text.len());
    let name = &text[..end];
    if !name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    *rest = &text[end..];
    Some(json!({ "type": "identifier", "name": name }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_keys_and_conditions() {
        let plus = shortcut("Mod+Shift++").unwrap();
        assert_eq!(
            (&plus["key"], &plus["modKey"], &plus["shiftKey"]),
            (&json!("+"), &json!(true), &json!(true))
        );
        assert_eq!(shortcut("esc").unwrap()["key"], "escape");
        for wrong in ["", "ctrl+", "ctrl", "a+b", "ctrl++x"] {
            assert_eq!(shortcut(wrong), None, "{wrong}");
        }
        assert_eq!(
            condition("a && !(b||c)").unwrap(),
            json!({ "type": "and", "left": { "type": "identifier", "name": "a" }, "right": { "type": "not", "node": {
                "type": "or", "left": { "type": "identifier", "name": "b" }, "right": { "type": "identifier", "name": "c" },
            }}})
        );
        for wrong in ["", "a b", "(a", "a &&", "1a", "a & b"] {
            assert_eq!(condition(wrong), None, "{wrong}");
        }
        assert_eq!(condition(&"(".repeat(200_000)), None);
        assert_eq!(
            rule(&json!({ "key": "f6", "command": "x", "when": 5 })),
            None
        );
    }
}
