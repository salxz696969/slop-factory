//! The commands and skills that Claude Code finds in the folder of a thread. The look at an account runs in a folder of
//! this app, so its list has only those of the person and not those of a project.

use crate::paths;
use crate::registry::{Call, Outcome, Registry};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

const MOST: usize = 300;
const DEEPEST: usize = 4;
/// What stands above a command is short, and the rest of it is not needed.
const READ: u64 = 16 * 1024;

pub fn register(registry: &mut Registry) {
    registry.method("projects.listCommands", "filesystem:read", list);
}

async fn list(call: Call) -> Outcome {
    let cwd = call.text("cwd").to_owned();
    let found = tokio::task::spawn_blocking(move || {
        let home = std::env::home_dir().and_then(|home| paths::real(&home));
        let folder = (!cwd.is_empty() && !paths::is_network(&cwd))
            .then(|| paths::real(&paths::tidy(&paths::from_client(&cwd))))
            .flatten();
        folder
            .map(|folder| commands_of(&folder, home.as_deref()))
            .unwrap_or_default()
    })
    .await?;
    Ok(Ok(json!({ "commands": found }).to_string()))
}

/// Those of the folder and of the folders above it up to its repository. The nearer one counts.
fn commands_of(folder: &Path, home: Option<&Path>) -> Vec<Value> {
    let mut found = BTreeMap::new();
    for folder in folder.ancestors() {
        // Those of the person are known already.
        if Some(folder) == home {
            break;
        }
        let own = folder.join(".claude");
        for entry in folders_in(&own.join("skills")) {
            let name = entry.file_name().to_string_lossy().into_owned();
            add(&mut found, &entry.path().join("SKILL.md"), name);
        }
        files_below(&mut found, &own.join("commands"), "", 0);
        if folder.join(".git").exists() {
            break;
        }
    }
    found.into_values().flatten().collect()
}

fn folders_in(folder: &Path) -> impl Iterator<Item = std::fs::DirEntry> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|entry| entry.path().is_dir()).take(MOST)
}

/// `review/api.md` is the command `review:api`.
fn files_below(
    found: &mut BTreeMap<String, Option<Value>>,
    folder: &Path,
    before: &str,
    depth: usize,
) {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries.take(MOST) {
        let path = entry.path();
        if path.is_dir() {
            if depth < DEEPEST {
                let before = format!("{before}{}:", entry.file_name().to_string_lossy());
                files_below(found, &path, &before, depth + 1);
            }
        } else if path.extension().is_some_and(|ending| ending == "md")
            && let Some(name) = path.file_stem()
        {
            add(found, &path, format!("{before}{}", name.to_string_lossy()));
        }
    }
}

/// `None` is one that only the agent may use. It still hides one of the same name further up.
fn add(found: &mut BTreeMap<String, Option<Value>>, file: &Path, name: String) {
    if found.len() >= MOST || found.contains_key(&name) || !file.is_file() {
        return;
    }
    let mut bytes = Vec::new();
    let Ok(open) = std::fs::File::open(file) else {
        return;
    };
    if open.take(READ).read_to_end(&mut bytes).is_ok() {
        let command = described(&name, &String::from_utf8_lossy(&bytes));
        found.insert(name, command);
    }
}

fn described(name: &str, text: &str) -> Option<Value> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (head, body) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---"))
        .unwrap_or(("", &text));
    if field(head, "user-invocable").is_some_and(|it| it == "false") {
        return None;
    }
    let first = || {
        let mut lines = body
            .lines()
            .map(|line| line.trim_start_matches(['#', '-', ' ']).trim());
        lines
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_owned()
    };
    let about = field(head, "description").unwrap_or_else(first);
    let mut out =
        json!({ "name": name, "description": about.chars().take(400).collect::<String>() });
    if let Some(hint) = field(head, "argument-hint") {
        out["input"] = json!({ "hint": hint });
    }
    Some(out)
}

/// One value of the lines above a command, also one that goes on over the next lines.
fn field(head: &str, name: &str) -> Option<String> {
    let mut lines = head.lines();
    let value = lines
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
        .trim();
    let is_block = matches!(value.trim_end_matches(['-', '+']), "" | "|" | ">");
    let value = if is_block {
        let more = lines.take_while(|line| line.starts_with([' ', '\t']) || line.is_empty());
        more.map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        let quoted = ['"', '\'']
            .into_iter()
            .find_map(|mark| value.strip_prefix(mark)?.strip_suffix(mark));
        quoted.unwrap_or(value).to_owned()
    };
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_commands_of_a_project_and_not_those_beyond_it() {
        let top = std::env::temp_dir().join(crate::assets::hex(&crate::time::random::<8>()));
        let write = |path: &str, text: &str| {
            let path = top.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        std::fs::create_dir_all(top.join("repo/.git")).unwrap();
        write(".claude/commands/beyond.md", "No.");
        write(
            "repo/.claude/commands/ship.md",
            "---\ndescription: \"Ship it\"\nargument-hint: [version]\n---\nGo.",
        );
        write(
            "repo/.claude/commands/api/check.md",
            "# Check the API\n\nMore.",
        );
        write(
            "repo/.claude/skills/tidy/SKILL.md",
            "---\nname: tidy\ndescription: >\n  Tidies\n  up\n---\n",
        );
        write(
            "repo/.claude/skills/hidden/SKILL.md",
            "---\nuser-invocable: false\n---\n",
        );
        write("repo/app/.claude/commands/ship.md", "Ship the app");
        let found = commands_of(&top.join("repo"), None);
        let about = |found: &[Value]| -> Vec<(String, String)> {
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            found
                .iter()
                .map(|it| (text(&it["name"]), text(&it["description"])))
                .collect()
        };
        let pair = |name: &str, about: &str| (name.to_owned(), about.to_owned());
        let wanted = [
            pair("api:check", "Check the API"),
            pair("ship", "Ship it"),
            pair("tidy", "Tidies up"),
        ];
        assert_eq!(about(&found), wanted);
        assert_eq!(found[1]["input"]["hint"], "[version]");
        let nearer = commands_of(&top.join("repo/app"), None);
        assert!(about(&nearer).contains(&pair("ship", "Ship the app")));
        assert!(commands_of(&top.join("repo"), Some(&top.join("repo"))).is_empty());
        std::fs::remove_dir_all(&top).unwrap();
    }
}
