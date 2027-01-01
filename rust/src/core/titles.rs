//! Titles that a model makes for threads, from their first message or, when the person asks, from
//! all of it. The prompts are those of `textGenerationPrompts.ts`.

use super::accounts::{self, Account, CLAUDE, CODEX};
use super::events::{self, Event, Table, get};
use super::runs::text;
use super::turn::merge;
use super::{limited, models, program};
use crate::App;
use crate::db::Failure;
use crate::extra::process;
use crate::time;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const WORK: &str = "thread-title.generate";
/// The row shimmers until then, so a slow model has no longer than this for a first title.
const FIRST_LIMIT: Duration = Duration::from_secs(45);
const LIMIT: Duration = Duration::from_secs(180);
pub const MOST_TEXT: usize = 8_000;
const MOST_OUTPUT: usize = 4 * 1024 * 1024;
const LONGEST: usize = 120;

/// Marks a thread as waiting for a title. `kind` says from what it is made.
pub fn wanted(command: &str, now: &str) -> Value {
    json!({ "requestId": command, "startedAt": now })
}

pub fn ask(tx: &Transaction, thread: &str, command: &str, kind: &Value) -> Result<(), Failure> {
    let now = time::now();
    tx.execute(
        "INSERT INTO orchestration_v2_effect_outbox (effect_id, command_id, thread_id, effect_type,
           payload_json, status, attempt_count, available_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6, ?6) ON CONFLICT(effect_id) DO NOTHING",
        params![
            format!("effect:{command}:{WORK}"),
            command,
            thread,
            WORK,
            json!({ "type": WORK, "kind": kind }).to_string(),
            now
        ],
    )?;
    Ok(())
}

/// Makes the title that `ask` wrote down. It returns at once.
pub fn make(app: &App, thread: &str, command: &str) {
    let (app, thread, command) = (app.clone(), thread.to_owned(), command.to_owned());
    tokio::spawn(async move {
        if let Err(error) = carry_out(&app, &thread, &command).await {
            eprintln!("a title could not be stored: {error}");
        }
    });
}

struct Asked {
    first: bool,
    prompt: String,
    before: String,
}

async fn carry_out(app: &App, thread: &str, command: &str) -> Result<(), Failure> {
    let instructions = app.settings.get()["threadTitleInstructions"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let (id, request) = (thread.to_owned(), command.to_owned());
    let Some(asked) = app
        .db
        .read(move |tx| read(tx, &id, &request, &instructions))
        .await?
    else {
        return finish(app, thread, command, false, Ok(None)).await;
    };
    let made = if asked.prompt.is_empty() {
        Err("This thread has no messages to title yet.".to_owned())
    } else if asked.first {
        tokio::time::timeout(FIRST_LIMIT, async {
            let mut pause = Duration::from_secs(2);
            loop {
                match generate(app, &asked.prompt).await {
                    Err(_) if pause < Duration::from_secs(8) => tokio::time::sleep(pause).await,
                    made => return made,
                }
                pause *= 2;
            }
        })
        .await
        .unwrap_or_else(|_| Err("The title took too long.".to_owned()))
    } else {
        generate(app, &asked.prompt).await
    };
    let made = made.map(|title| {
        let same = title == "New thread" || (!asked.first && title == asked.before.trim());
        (!same).then_some(title)
    });
    finish(app, thread, command, asked.first, made).await
}

fn read(
    tx: &Connection,
    id: &str,
    command: &str,
    instructions: &str,
) -> Result<Option<Asked>, Failure> {
    let Some(thread) = get(tx, Table::Threads, id)? else {
        return Ok(None);
    };
    // The person gave it a name, or asked again.
    if thread["titleRegeneration"]["requestId"] != command {
        return Ok(None);
    }
    let work: String = tx.query_row(
        "SELECT payload_json FROM orchestration_v2_effect_outbox WHERE effect_id = ?1",
        [format!("effect:{command}:{WORK}")],
        |row| row.get(0),
    )?;
    let kind = serde_json::from_str::<Value>(&work)?["kind"].take();
    let project: String = tx.query_row(
        "SELECT title FROM projection_projects WHERE project_id = ?1",
        [text(&thread, "projectId")],
        |row| row.get(0),
    )?;
    let first = kind["type"] == "initial";
    let (said, files) = if first {
        let message = get(tx, Table::Messages, text(&kind, "messageId"))?.unwrap_or_default();
        let files = files_of(&message);
        (shorten(text(&message, "text"), MOST_TEXT), files)
    } else {
        (conversation(tx, id)?, String::new())
    };
    let before = text(&thread, "title").to_owned();
    let source = super::fork::said_before(tx, &thread)?;
    let source = source.map(|(title, said)| (title, formatted(&said)));
    let prompt = if said.trim().is_empty() && files.is_empty() && source.is_none() {
        String::new()
    } else {
        prompt(
            first,
            &said,
            &files,
            &before,
            &project,
            instructions,
            source.as_ref(),
        )
    };
    Ok(Some(Asked {
        first,
        prompt,
        before,
    }))
}

/// The files with a message, one on each line.
pub fn files_of(message: &Value) -> String {
    let files = message["attachments"].as_array().into_iter().flatten();
    let files: Vec<_> = files
        .map(|file| {
            format!(
                "- {} ({}, {} bytes)",
                text(file, "name"),
                text(file, "mimeType"),
                file["sizeBytes"]
            )
        })
        .collect();
    files.join("\n")
}

/// Keeps the start and the end of a long text.
pub fn shorten(text: &str, most: usize) -> String {
    const LEFT_OUT: &str = "\n[…]\n";
    if text.len() <= most {
        return text.to_owned();
    }
    let half = (most - LEFT_OUT.len()) / 2;
    let (mut head, mut tail) = (half, text.len() - half);
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}{LEFT_OUT}{}", &text[..head], &text[tail..])
}

/// What people said counts most for a title, so every message of theirs gets a fair part, and the
/// answers get what is left, the newest first.
fn conversation(tx: &Connection, thread: &str) -> Result<String, Failure> {
    let mut statement = tx.prepare_cached(
        "SELECT role, json_extract(payload_json, '$.text') FROM orchestration_v2_projection_messages
         WHERE thread_id = ?1 AND role IN ('user', 'assistant') AND streaming = 0
           AND json_extract(payload_json, '$.notification') IS NULL ORDER BY created_at, rowid",
    )?;
    let all: Vec<(String, String)> = statement
        .query_map([thread], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(formatted(&all))
}

fn formatted(all: &[(String, String)]) -> String {
    let people = all.iter().filter(|(role, _)| role == "user").count().max(1);
    let share = ((MOST_TEXT - 2_000) / people).clamp(120, 2_000);
    let mut left = MOST_TEXT;
    let mut parts = vec![None; all.len()];
    for wanted in ["user", "assistant"] {
        for (index, (role, said)) in all.iter().enumerate().rev() {
            if role != wanted || said.trim().is_empty() || left < 200 {
                continue;
            }
            let part = format!(
                "{}:\n{}",
                role.to_uppercase(),
                shorten(said.trim(), share.min(left))
            );
            left = left.saturating_sub(part.len() + 2);
            parts[index] = Some(part);
        }
    }
    parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n")
}

fn prompt(
    first: bool,
    said: &str,
    files: &str,
    before: &str,
    project: &str,
    instructions: &str,
    source: Option<&(String, String)>,
) -> String {
    let mut out = if first {
        include_str!("title-new.txt")
    } else {
        include_str!("title-again.txt")
    }
    .to_owned();
    if !instructions.is_empty() {
        let own = "- Follow the user's title instructions at the end of this prompt. Where they conflict with these rules, including on length and format, they win.";
        let (start, end) = (
            "- Write a natural, specific sidebar label",
            "or use ellipses.",
        );
        if let (Some(from), Some(to)) = (out.find(start), out.find(end)) {
            out.replace_range(from..to + end.len(), own);
        }
    }
    out = out
        .replace("\"{PROJECT}\"", &json!(project).to_string())
        .replace("\"{BEFORE}\"", &json!(before).to_string());
    // The template ends with what the text below it is, and the text.
    if let (Some((title, history)), Some((rules, label))) = (source, out.rsplit_once("\n\n")) {
        let label = label.replacen(":\n", " after the fork:\n", 1);
        let source = format!(
            include_str!("title-fork.txt"),
            title = json!(title),
            history = history.replace("{MESSAGE}", "{ MESSAGE }"),
        );
        out = format!("{rules}\n\n{}\n\n{label}", source.trim_end());
    }
    // Last, because a message can hold such a mark too.
    out = out.replacen("{MESSAGE}", said, 1);
    if !instructions.is_empty() {
        out += &format!("\n\nTitle instructions from the user:\n{instructions}");
    }
    if !files.is_empty() {
        out += &format!("\n\nAttachment metadata:\n{}", shorten(files, 4_000));
    }
    out
}

/// The account and model for small texts: the one in the settings, or another that is there.
fn writer(app: &App, chosen: &Value) -> Result<(Account, Value), String> {
    let settings = app.settings.get();
    let mut chosen = chosen.clone();
    if !chosen.is_object() {
        chosen = settings["textGenerationModelSelection"].clone();
    }
    if !chosen.is_object() {
        chosen = json!({ "instanceId": CODEX, "model": "gpt-6-luna", "options": [{ "id": "reasoningEffort", "value": "low" }] });
    }
    let all = accounts::known(app);
    let works = |account: &&Account| {
        !accounts::speaks_acp(account.driver) && account.enabled && account.program().is_ok()
    };
    if let Some(account) = all
        .iter()
        .filter(works)
        .find(|account| account.id == text(&chosen, "instanceId"))
    {
        return Ok((account.clone(), chosen));
    }
    let account = all
        .iter()
        .find(works)
        .ok_or("No agent is there to make a title.")?;
    let model = if account.driver == CLAUDE {
        "claude-haiku-5-5"
    } else {
        "gpt-6-luna"
    };
    Ok((
        account.clone(),
        json!({ "instanceId": account.id, "model": model }),
    ))
}

/// Whether the account for small texts is signed in and has something left, for what can wait.
pub fn small_text_has_room(app: &App) -> bool {
    let Ok((account, choice)) = writer(app, &Value::Null) else {
        return false;
    };
    let providers = app.shared::<super::Core>().providers.all();
    let known = providers
        .iter()
        .find(|one| one["instanceId"] == *account.id);
    known.is_some_and(|one| {
        let (model, now) = (text(&choice, "model"), time::now_ms());
        one["status"] == "ready"
            && one["auth"]["status"] != "unauthenticated"
            && !limited::is_used(one, model, limited::NEARLY_USED, now)
    })
}

/// Asks a model for a small object with these fields. `chosen` is the model that a setting names
/// for this; without one it is the model for all small texts. `what` tells Codex what it is for.
pub async fn small_text(
    app: &App,
    chosen: &Value,
    prompt: &str,
    schema: &Value,
    what: &str,
) -> Result<Value, String> {
    let (account, choice) = writer(app, chosen)?;
    // One folder, because Claude Code keeps a record of every folder it runs in.
    let folder = app.identity.data_dir.join("caches").join("title");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    if account.driver == CLAUDE {
        claude(&account, &choice, prompt, schema, &folder).await
    } else {
        codex(app, &account, &choice, (prompt, what), schema, &folder).await
    }
}

async fn generate(app: &App, prompt: &str) -> Result<String, String> {
    let schema = json!({
        "type": "object", "additionalProperties": false, "required": ["title", "needsRefinement"],
        "properties": { "title": { "type": "string" }, "needsRefinement": { "type": "boolean" } },
    });
    let made = small_text(app, &Value::Null, prompt, &schema, "thread_title").await?;
    let title = made["title"].as_str();
    let title = tidy(title.ok_or("The model returned no title.")?);
    if title.eq_ignore_ascii_case("title") {
        return Err("The model returned the placeholder title \"title\".".into());
    }
    Ok(title)
}

async fn run(
    account: &Account,
    arguments: &[String],
    folder: &Path,
    input: &str,
) -> Result<String, String> {
    let mut command = program::command(&account.program()?);
    account.prepare(&mut command);
    process::own_group(&mut command);
    command.args(arguments).current_dir(folder);
    let limits = process::Limits {
        time: LIMIT,
        bytes: MOST_OUTPUT,
    };
    let output = process::run_whole(command, Some(input.as_bytes()), limits)
        .await
        .map_err(|error| error.to_string())?
        .ok_or("The program did not answer in time.")?;
    let shown = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.code == Some(0) {
        return Ok(shown);
    }
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let error = if error.is_empty() { shown } else { error };
    let last = error
        .lines()
        .last()
        .unwrap_or("The program failed without a reason.");
    Err(last.chars().take(300).collect())
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

async fn claude(
    account: &Account,
    choice: &Value,
    prompt: &str,
    schema: &Value,
    folder: &Path,
) -> Result<Value, String> {
    let choice = models::choice(choice);
    let mut settings = account.claude_settings(folder)?;
    settings["disableAllHooks"] = json!(true);
    merge(&mut settings, &choice.settings);
    let mut arguments = words(&[
        "-p",
        "--output-format",
        "json",
        "--json-schema",
        &schema.to_string(),
        "--model",
        &choice.model,
    ]);
    if let Some(effort) = &choice.effort {
        arguments.extend(words(&["--effort", effort]));
    }
    arguments.extend(words(&[
        "--settings",
        &settings.to_string(),
        "--tools",
        "",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--permission-mode",
        "dontAsk",
    ]));
    let answer = run(account, &arguments, folder, prompt).await?;
    let answer: Value = serde_json::from_str(&answer)
        .map_err(|_| "Claude CLI returned unexpected output format.")?;
    // A list of messages, with the result last, or only the result.
    let result = answer
        .as_array()
        .and_then(|all| all.last())
        .unwrap_or(&answer);
    let made = result["structured_output"].clone();
    if !made.is_object() {
        return Err("Claude CLI returned unexpected output format.".into());
    }
    Ok(made)
}

/// A file that is only there while a text is made, also when nobody waits for that any more.
struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn codex(
    app: &App,
    account: &Account,
    choice: &Value,
    (prompt, what): (&str, &str),
    schema: &Value,
    folder: &Path,
) -> Result<Value, String> {
    let off = words(&[
        "--config",
        "features.connectors=false",
        "--config",
        "features.plugins=false",
        "--config",
        "features.apps=false",
    ]);
    // Other servers of the person could act on what is in the message, so they are turned off one
    // by one. When they cannot be listed there is no title.
    let list = [
        account.codex_arguments(true),
        off.clone(),
        words(&["mcp", "list", "--json"]),
    ]
    .concat();
    let listed = run(account, &list, folder, "").await?;
    let servers: Vec<Value> = serde_json::from_str(&listed)
        .map_err(|_| "Codex could not list its MCP servers to turn them off for this request.")?;
    let servers: Vec<&str> = servers
        .iter()
        .filter(|server| server["enabled"] == true)
        .filter_map(|server| server["name"].as_str())
        .collect();
    let id = time::uuid();
    let rules = Passing(folder.join(format!("{id}.schema.json")));
    let answer = Passing(folder.join(format!("{id}.answer.json")));
    std::fs::write(&rules.0, schema.to_string()).map_err(|error| error.to_string())?;
    let mut arguments = words(&["exec"]);
    let table: Vec<_> = servers
        .iter()
        .map(|name| format!("{}={{enabled=false}}", json!(name)))
        .collect();
    let table = words(&["--config", &format!("mcp_servers={{{}}}", table.join(","))]);
    // Where the account's own arguments send the text, such as another address or a profile.
    let own = account.codex_arguments(false);
    let own_table = own.iter().any(|word| {
        word.split_once("mcp_servers")
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('='))
    });
    if !servers.is_empty() {
        arguments.extend(table.clone());
    }
    arguments.extend(own);
    arguments.extend(off);
    if !servers.is_empty() && own_table {
        arguments.extend(table);
    }
    for name in servers.iter().filter(|name| !name.contains(['.', '='])) {
        arguments.extend(words(&[
            "--config",
            &format!("mcp_servers.{name}.enabled=false"),
        ]));
    }
    // `daybreak=true` of the person fails with models that do not have it. With strict rules, a
    // Codex before 0.161 refuses the word itself.
    let strict = arguments.iter().any(|word| word == "--strict-config");
    let version = if strict {
        let program = account.program()?;
        let asking = super::providers::version(&program, account);
        let asked = tokio::time::timeout(Duration::from_secs(10), asking).await;
        asked.unwrap_or_default()
    } else {
        None
    };
    if !strict || version.is_some_and(|version| models::new_enough(Some(&version), Some("0.161.0")))
    {
        arguments.extend(words(&["--config", "daybreak=false"]));
    }
    let model = super::providers::codex_model_for(app, account, text(choice, "model"));
    let options = choice["options"].as_array().into_iter().flatten();
    let effort = options
        .filter(|option| option["id"] == "reasoningEffort")
        .find_map(|option| option["value"].as_str())
        .unwrap_or("low");
    arguments.extend(words(&[
        "--ephemeral",
        "--thread-source",
        what,
        "--skip-git-repo-check",
        "-s",
        "read-only",
        "--model",
        &model,
        "--config",
        &format!("model_reasoning_effort=\"{effort}\""),
        "--config",
        "features.codex_hooks=false",
        "--config",
        "features.hooks=false",
        "--output-schema",
        &rules.0.to_string_lossy(),
        "--output-last-message",
        &answer.0.to_string_lossy(),
        "-",
    ]));
    let ran = run(account, &arguments, folder, prompt).await;
    let made = std::fs::read_to_string(&answer.0).unwrap_or_default();
    ran?;
    serde_json::from_str(&made).map_err(|_| "Codex returned unexpected output.".into())
}

/// One line without quotes around it, and not too long. As `sanitizeThreadTitle`.
fn tidy(title: &str) -> String {
    let line = title.trim().lines().next().unwrap_or_default().trim();
    let quoted = ['\'', '"', '`'].iter().find_map(|mark| {
        line.strip_prefix(*mark)?
            .strip_suffix(*mark)
            .filter(|inside| !inside.contains(*mark))
    });
    let title = quoted
        .unwrap_or(line)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        return "New thread".into();
    }
    if title.chars().count() <= LONGEST {
        return title;
    }
    let short: String = title.chars().take(LONGEST - 3).collect();
    format!("{}...", short.trim_end())
}

/// Stores the title, or that there is none, unless the person changed it meanwhile.
async fn finish(
    app: &App,
    thread: &str,
    command: &str,
    first: bool,
    made: Result<Option<String>, String>,
) -> Result<(), Failure> {
    if made.is_err() {
        // The reason can repeat what the thread is about. It is in the record of the thread.
        eprintln!("a title could not be made");
    }
    let (id, request) = (thread.to_owned(), command.to_owned());
    let renamed = app
        .db
        .write(move |tx| {
            let now = time::now();
            tx.execute(
                "UPDATE orchestration_v2_effect_outbox SET status = 'succeeded', attempt_count = attempt_count + 1,
                   updated_at = ?1, completed_at = ?1 WHERE effect_id = ?2",
                params![now, format!("effect:{request}:{WORK}")],
            )?;
            let Some(mut thread) = get(tx, Table::Threads, &id)? else {
                return Ok(None);
            };
            if thread["titleRegeneration"]["requestId"] != request.as_str() || !thread["deletedAt"].is_null() {
                return Ok(None);
            }
            let (status, title, why) = match made {
                Ok(Some(title)) => ("renamed", Some(title), None),
                Ok(None) => ("unchanged", None, None),
                Err(why) => ("failed", None, Some(why)),
            };
            if let Some(title) = &title {
                merge(&mut thread, &json!({ "title": title, "titleRenamed": false }));
            } else if thread["titleRenamed"] != true {
                thread["titleRenamed"] = json!(false);
            }
            if !first {
                let mut last = json!({ "status": status });
                if let Some(why) = why {
                    last["message"] = json!(why);
                }
                merge(&mut last, &json!({ "requestId": request, "completedAt": now }));
                thread["lastTitleRegeneration"] = last;
            }
            merge(&mut thread, &json!({ "titleRegeneration": null, "updatedAt": now }));
            let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
            let command = format!("{request}:title-complete");
            let last = events::append(tx, &id, Some(&command), vec![Event::new("thread.metadata-updated", thread, meta)])?;
            events::write_receipt(tx, (&command, "thread.title.regeneration.complete"), ("thread", &id), Ok(last))?;
            Ok(title)
        })
        .await?;
    if let Some(title) = renamed {
        super::commands::tell_title(app, thread, &title).await;
    }
    Ok(())
}

/// Titles that the last server did not get to.
pub async fn left_over(app: &App) -> Result<(), Failure> {
    let waiting: Vec<(String, String)> = app
        .db
        .read(|tx| {
            let mut statement = tx.prepare(
                "SELECT thread_id, command_id FROM orchestration_v2_effect_outbox WHERE status = 'pending' AND effect_type = ?1",
            )?;
            Ok(statement.query_map([WORK], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?)
        })
        .await?;
    for (thread, command) in waiting {
        make(app, &thread, &command);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidies_what_a_model_says() {
        assert_eq!(tidy("  \"Login page fix\"\nmore"), "Login page fix");
        assert_eq!(tidy("Say \"hi\" and \"bye\""), "Say \"hi\" and \"bye\"");
        assert_eq!(tidy(" "), "New thread");
        assert_eq!(tidy(&"a".repeat(200)).chars().count(), LONGEST);
    }

    #[test]
    fn puts_the_message_where_it_belongs() {
        let plain = prompt(
            true,
            "Fix {MESSAGE} \"{PROJECT}\"",
            "",
            "",
            "My \"app\"",
            "",
            None,
        );
        assert!(plain.ends_with("User message:\nFix {MESSAGE} \"{PROJECT}\""));
        assert!(plain.contains(r#"(\"My \\\"app\\\"\")"#) || plain.contains(r#"("My \"app\"")"#));
        let own = prompt(false, "x", "", "Old", "P", "In Dutch", None);
        assert!(own.contains("The previous title was \"Old\"."));
        assert!(
            !own.contains("Aim for 24 characters")
                && own.ends_with("Title instructions from the user:\nIn Dutch")
        );
        let source = ("Old \"one\"".to_owned(), "USER:\n{MESSAGE}".to_owned());
        let fork = prompt(true, "new way", "", "", "P", "", Some(&source));
        assert!(fork.contains("a fork of the thread \"Old \\\"one\\\"\"."));
        assert!(fork.ends_with("USER:\n{ MESSAGE }\n\nUser message after the fork:\nnew way"));
        assert!(shorten(&"é".repeat(9000), 100).len() <= 100);
    }
}
