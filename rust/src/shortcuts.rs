//! The person's own shortcuts from `keybindings.json`, in the form that the app works with. As
//! `packages/shared/src/keybindings.ts` reads them; the app adds the usual ones for the rest.

use crate::App;
use crate::config::ConfigParts;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use crate::settings::lenient;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The method of the Rust app, which gives commands all their keys at once. The two of the contract refuse commands that
/// the web app does not know, and change one key at a time.
pub const CHANGE: &str = "slopFactory.changeShortcuts";
const SCOPE: &str = "settings:write";

/// More rules than this are not kept, and no condition is nested deeper.
const MOST: usize = 256;
const DEEPEST: usize = 64;

/// One change of the file at a time.
#[derive(Default)]
struct Writer(Mutex<()>);

pub fn register(registry: &mut Registry, config: &mut ConfigParts) {
    registry.share(Arc::new(Writer::default()));
    registry.lasting(CHANGE, SCOPE, |call| save(call, change));
    registry.lasting("server.upsertKeybinding", SCOPE, |call| save(call, upsert));
    registry.lasting("server.removeKeybinding", SCOPE, |call| save(call, remove));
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
            tell(&app, &folder);
        }
    }
}

/// Every open window gets the rules of the file. Gives them.
fn tell(app: &App, folder: &Path) -> Value {
    let (rules, issues) = read(folder);
    let now = json!({ "keybindings": rules, "issues": issues, "overridesOnly": true });
    app.config
        .send(&json!({ "version": 1, "type": "keybindingsUpdated", "payload": now }));
    now
}

// --- Changes ---

type Entries = Vec<Value>;
type Changed = Result<Entries, &'static str>;

async fn save(call: Call, work: fn(Entries, &Value) -> Changed) -> Outcome {
    let (app, asked) = (call.app, call.payload);
    let folder = app.identity.data_dir.clone();
    let file = folder.join("keybindings.json");
    let done = tokio::task::spawn_blocking(move || {
        let writer = app.shared::<Writer>();
        let _held = writer.0.lock().unwrap_or_else(|held| held.into_inner());
        rewrite(&file, |entries| work(entries, &asked)).map(|()| tell(&app, &folder))
    });
    Ok(match done.await? {
        Ok(now) => Ok(now.to_string()),
        Err((file, detail)) => Err(failed(json!({
            "_tag": "KeybindingsConfigParseError", "configPath": file, "detail": detail,
        }))),
    })
}

/// Changes the list in the file. A file that is not plain JSON stays as it is, because writing it again would lose
/// what is wrong in it, and comments.
fn rewrite(
    file: &Path,
    work: impl FnOnce(Entries) -> Changed,
) -> Result<(), (PathBuf, &'static str)> {
    let problem = |detail| (file.to_owned(), detail);
    let entries = match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| {
            problem("keybindings.json is not valid JSON, so it was not changed. Repair it first.")
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return Err(problem("keybindings.json could not be read.")),
    };
    let (before, count) = (entries.clone(), entries.len());
    let entries = work(entries).map_err(problem)?;
    if entries == before {
        return Ok(());
    }
    if entries.len() > MOST && entries.len() > count {
        return Err(problem("keybindings.json has no room for more entries."));
    }
    let text = serde_json::to_string_pretty(&entries).map_err(|_| problem("It was not saved."))?;
    crate::activity::replace(file, format!("{text}\n").as_bytes())
        .map_err(|_| problem("keybindings.json could not be written."))
}

const UNFIT: &str = "This is not a shortcut that can be saved.";

/// An entry of the file for a command, or nothing when nobody could read it again.
fn entry_of(command: &Value, asked: &Value) -> Option<Value> {
    let name = command
        .as_str()
        .filter(|name| (1..=64).contains(&name.len()))?;
    let plain = |letter: char| letter.is_ascii_alphanumeric() || ".-".contains(letter);
    let mut entry = json!({ "key": asked["key"].as_str()?.trim(), "command": name });
    if !asked["when"].is_null() {
        entry["when"] = asked["when"].as_str()?.trim().into();
    }
    rule(&entry)
        .filter(|_| name.chars().all(plain))
        .map(|_| entry)
}

/// `{ "changes": [{ "command", "rules": [{ "key", "when"? }] }] }`: the rules take the place of all entries that a
/// command has, and without any its usual keys count again. They go to the end, where they win.
fn change(mut entries: Entries, asked: &Value) -> Changed {
    let changes = asked["changes"].as_array().ok_or(UNFIT)?;
    for change in changes {
        let command = change["command"].as_str().ok_or(UNFIT)?;
        let rules = change["rules"].as_array().ok_or(UNFIT)?.iter();
        let new: Option<Entries> = rules
            .map(|rule| entry_of(&change["command"], rule))
            .collect();
        entries.retain(|entry| entry["command"] != command);
        entries.extend(new.ok_or(UNFIT)?);
    }
    Ok(entries)
}

fn is_same(entry: &Value, other: &Value) -> bool {
    ["key", "command", "when"]
        .iter()
        .all(|part| entry[part] == other[part])
}

/// As `upsertKeybindingRule` of the original, for the web app and the phone. The original also writes down the usual
/// keys that the command keeps; this server does not know them.
fn upsert(mut entries: Entries, asked: &Value) -> Changed {
    let new = entry_of(&asked["command"], asked).ok_or(UNFIT)?;
    entries.retain(|entry| !is_same(entry, &new) && !is_same(entry, &asked["replace"]));
    entries.push(new);
    Ok(entries)
}

fn remove(mut entries: Entries, asked: &Value) -> Changed {
    if !asked["key"].is_string() || !asked["command"].is_string() {
        return Err(UNFIT);
    }
    entries.retain(|entry| !is_same(entry, asked));
    Ok(entries)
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

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(crate::time::uuid());
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn a_change_keeps_every_other_entry_and_its_place() {
        let folder = folder();
        let file = folder.join("keybindings.json");
        let foreign = json!({ "command": "theme.select", "key": "mod+alt+a", "note": "mine" });
        let broken = json!({ "key": 5 });
        let sidebar = json!({ "key": "mod+b", "command": "sidebar.toggle" });
        let old = json!({ "key": "mod+n", "command": "chat.new", "when": "!terminalFocus" });
        let all = json!([foreign, old, broken, sidebar]);
        std::fs::write(&file, all.to_string()).unwrap();
        let asked = json!({ "changes": [{ "command": "chat.new", "rules": [
            { "key": "alt+q", "when": "!terminalFocus" }, { "key": "ctrl++", "when": "!terminalFocus" },
        ] }] });
        rewrite(&file, |entries| change(entries, &asked)).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let new =
            |key: &str| json!({ "key": key, "command": "chat.new", "when": "!terminalFocus" });
        assert_eq!(
            saved,
            json!([foreign, broken, sidebar, new("alt+q"), new("ctrl++")])
        );
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("\"command\": \"theme.select\",\n    \"key\"")
        );
        // Without rules the usual keys count again.
        let asked = json!({ "changes": [{ "command": "chat.new", "rules": [] }] });
        rewrite(&file, |entries| change(entries, &asked)).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved, json!([foreign, broken, sidebar]));
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            1,
            "no other file stays"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_broken_file_and_wrong_rules_change_nothing() {
        let folder = folder();
        let file = folder.join("keybindings.json");
        let good = json!({ "changes": [{ "command": "chat.new", "rules": [{ "key": "alt+q" }] }] });
        for text in ["[{ \"key\": ", "{}", "[] // mine", ""] {
            std::fs::write(&file, text).unwrap();
            assert!(rewrite(&file, |entries| change(entries, &good)).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        std::fs::write(&file, "[]").unwrap();
        for (command, key, when) in [
            ("chat.new", "a+b", "x"),
            ("chat.new", "alt+q", "(x"),
            ("chat new", "alt+q", "x"),
            ("", "alt+q", "x"),
        ] {
            let rule = json!({ "key": key, "when": when });
            let asked = json!({ "changes": [{ "command": command, "rules": [rule] }] });
            assert!(rewrite(&file, |entries| change(entries, &asked)).is_err());
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[]");
        // Without a file there is one afterwards.
        std::fs::remove_file(&file).unwrap();
        rewrite(&file, |entries| change(entries, &good)).unwrap();
        assert_eq!(read(&folder).0[0]["command"], "chat.new");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_methods_of_the_contract_change_one_entry() {
        let one = |key: &str| json!({ "key": key, "command": "chat.new" });
        let (first, second) = (one("alt+q"), one("alt+w"));
        let all = upsert(vec![first.clone()], &second).unwrap();
        assert_eq!(all, [first.clone(), second.clone()]);
        let mut asked = one("alt+e");
        asked["replace"] = first;
        let all = upsert(all, &asked).unwrap();
        assert_eq!(all, [second.clone(), one("alt+e")]);
        assert_eq!(remove(all, &second).unwrap(), [one("alt+e")]);
        assert!(upsert(Vec::new(), &json!({ "key": "ctrl", "command": "chat.new" })).is_err());
        assert!(remove(Vec::new(), &json!({})).is_err());
    }
}
