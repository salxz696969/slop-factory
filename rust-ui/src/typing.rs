//! What the person types and pastes into a terminal, in parts that the server takes. A large paste goes
//! part by part, and what is typed meanwhile waits behind it. Ctrl+C ends a paste that is still going on.

use crate::app::{App, Topic};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};

/// The most letters of one message, in the units of JavaScript.
const MOST: usize = 65_536;

struct Part {
    data: String,
    /// The kind of a paste in parts, and which part this is.
    frame: Option<(&'static str, &'static str)>,
}

/// What waits for one terminal, by its thread and its number.
#[derive(Default)]
pub struct Typing {
    waiting: HashMap<(String, String), Line>,
}

#[derive(Default)]
struct Line {
    parts: VecDeque<Part>,
    /// A paste of this kind has begun and not ended.
    open: Option<&'static str>,
}

fn cut(data: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut units = 0;
    for letter in data.chars() {
        if units + letter.len_utf16() > MOST {
            parts.push(String::new());
            units = 0;
        }
        units += letter.len_utf16();
        if let Some(part) = parts.last_mut() {
            part.push(letter);
        }
    }
    parts
}

fn frames(data: &str) -> Vec<Part> {
    if data.len() <= MOST {
        return vec![Part { data: data.to_owned(), frame: None }];
    }
    let bracketed = data.starts_with("\x1b[200~") && data.ends_with("\x1b[201~");
    let kind = if bracketed { "bracketedPaste" } else { "plainWrite" };
    let parts = cut(data);
    let last = parts.len() - 1;
    let frame = |place| match place {
        _ if last == 0 => None,
        0 => Some((kind, "start")),
        place if place == last => Some((kind, "end")),
        _ => Some((kind, "continue")),
    };
    parts.into_iter().enumerate().map(|(place, data)| Part { data, frame: frame(place) }).collect()
}

/// Closes a paste, so that the shell does not wait for its end.
fn abort(kind: &'static str) -> Part {
    let data = if kind == "bracketedPaste" { "\x1b[201~" } else { "" };
    Part { data: data.to_owned(), frame: Some((kind, "abort")) }
}

impl App {
    pub fn type_into(&mut self, owner: &str, id: &str, data: &str) {
        let key = (owner.to_owned(), id.to_owned());
        let parts = frames(data);
        let stops = parts.len() == 1 && data.contains(['\x03', '\x04']);
        if let Some(line) = self.typing.waiting.get_mut(&key).filter(|_| stops) {
            line.parts.clear();
            line.parts.extend(line.open.take().map(abort));
        } else if parts.len() > 1 || self.typing.waiting.contains_key(&key) {
            let known = self.typing.waiting.contains_key(&key);
            self.typing.waiting.entry(key.clone()).or_default().parts.extend(parts);
            if !known {
                self.type_next(key);
            }
            return;
        }
        self.ask("terminal.write", write(owner, id, &parts[0]), Topic::Action(FAILED));
    }

    /// Sends the next part once the one before it has arrived.
    fn type_next(&mut self, key: (String, String)) {
        let Some(line) = self.typing.waiting.get_mut(&key) else { return };
        let Some(part) = line.parts.pop_front() else {
            self.typing.waiting.remove(&key);
            return;
        };
        line.open = part.frame.filter(|(_, phase)| matches!(*phase, "start" | "continue")).map(|(kind, _)| kind);
        let write = write(&key.0, &key.1, &part);
        self.ask("terminal.write", write, Topic::Typed(key.0, key.1));
    }

    pub fn hear_typed(&mut self, owner: String, id: String, outcome: Result<Value, String>) {
        let key = (owner, id);
        if let Err(problem) = outcome {
            // The rest makes no sense without this part.
            if let Some(line) = self.typing.waiting.get_mut(&key) {
                line.parts.clear();
                line.parts.extend(line.open.take().map(abort));
            }
            self.say(format!("{FAILED}. {problem}"));
        }
        self.type_next(key);
    }
}

const FAILED: &str = "The terminal did not get what you typed";

fn write(owner: &str, id: &str, part: &Part) -> Value {
    let mut write = json!({ "threadId": owner, "terminalId": id, "data": part.data });
    if let Some((kind, phase)) = part.frame {
        write[kind] = phase.into();
    }
    write
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_paste_goes_in_parts_and_in_order() {
        let (mut app, mut wire) = crate::app::fake::window();
        let long = format!("\x1b[200~{}😀{}\x1b[201~", "a".repeat(MOST - 7), "b".repeat(MOST));
        app.type_into("a", "term-1", &long);
        app.type_into("a", "term-1", "ls\r");
        app.type_into("a", "term-2", "elsewhere");
        let (first, one) = wire.asked("terminal.write");
        assert_eq!((one["bracketedPaste"].as_str(), one["data"].as_str().unwrap().len()), (Some("start"), MOST - 1));
        // Another terminal does not wait.
        assert_eq!(wire.asked("terminal.write").1["terminalId"], "term-2");
        app.finish(first, Ok(Value::Null));
        let (second, two) = wire.asked("terminal.write");
        assert!(two["bracketedPaste"] == "continue" && two["data"].as_str().unwrap().starts_with('😀'));
        app.finish(second, Ok(Value::Null));
        let (third, three) = wire.asked("terminal.write");
        assert_eq!((three["bracketedPaste"].as_str(), three["data"].as_str()), (Some("end"), Some("bb\x1b[201~")));
        app.finish(third, Ok(Value::Null));
        let (last, typed) = wire.asked("terminal.write");
        assert_eq!((typed["data"].as_str(), &typed["plainWrite"]), (Some("ls\r"), &Value::Null));
        app.finish(last, Ok(Value::Null));
        assert!(app.typing.waiting.is_empty());
        // Ctrl+C goes at once and takes the place of the rest.
        app.type_into("a", "term-1", &"c".repeat(MOST * 3));
        let (first, _) = wire.asked("terminal.write");
        app.type_into("a", "term-1", "\x03");
        assert_eq!(wire.asked("terminal.write").1["data"], "\x03");
        app.finish(first, Ok(Value::Null));
        let (end, closed) = wire.asked("terminal.write");
        assert_eq!((closed["plainWrite"].as_str(), closed["data"].as_str()), (Some("abort"), Some("")));
        app.finish(end, Ok(Value::Null));
        assert!(app.typing.waiting.is_empty());
    }
}
