//! A name for the branch of a new worktree, which a model makes from the first message. The agent
//! starts on the branch with that name. The original is `generateBranchNameFor` in
//! `ThreadLaunchService.ts`.

use super::events::{self, Event, Table, get};
use super::runs::{self, text};
use super::turn::merge;
use super::{ids, titles};
use crate::App;
use crate::db::Failure;
use crate::extra::run_git;
use crate::time;
use rusqlite::Transaction;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

/// The agent waits for the name, and a busy service would hold it for minutes.
const LIMIT: Duration = Duration::from_secs(20);
/// The names of a repository are looked at and taken one thread at a time.
static RENAMING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Naming {
    mode: String,
    prefix: String,
    instructions: String,
    writer: Value,
}

impl Naming {
    fn of(app: &App, project: &str) -> Self {
        let settings = app.settings.get();
        let own = &settings["projectSettingsOverrides"][project];
        let of = |name: &str| match &own[name] {
            Value::Null => settings[name].clone(),
            value => value.clone(),
        };
        let words = |name: &str, usual: &str| of(name).as_str().unwrap_or(usual).trim().to_owned();
        Self {
            mode: words("branchNamingMode", "static"),
            prefix: words("branchNamePrefix", "slop"),
            instructions: words("branchNameInstructions", ""),
            writer: of("sourceControlWriterModelSelection"),
        }
    }

    /// As `formatGeneratedBranchName`.
    fn finish(&self, made: &str) -> String {
        if self.mode == "custom" {
            return made.trim().to_owned();
        }
        let branch = tidy(made);
        let parts = self.prefix.split('/').map(|part| {
            let is_kept = |c: char| c.is_ascii_alphanumeric() || c == '_';
            dashed(part, is_kept).trim_matches('-').to_owned()
        });
        let prefix: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        if self.mode != "static" || prefix.is_empty() {
            return branch;
        }
        format!("{}/{branch}", prefix.join("/"))
    }
}

/// Puts one dash in place of each run of other letters and of dashes.
fn dashed(text: &str, is_kept: impl Fn(char) -> bool) -> String {
    let mut out = String::new();
    for letter in text.chars() {
        if is_kept(letter) {
            out.push(letter);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out
}

/// As `sanitizeBranchFragment`.
fn tidy(made: &str) -> String {
    let mut latin = made.to_lowercase();
    for (letter, plain) in [
        ("đ", "d"),
        ("ð", "d"),
        ("ß", "ss"),
        ("ł", "l"),
        ("ø", "o"),
        ("æ", "ae"),
        ("œ", "oe"),
        ("þ", "th"),
        ("ħ", "h"),
        ("ı", "i"),
        ("ŋ", "n"),
        ("ŧ", "t"),
    ] {
        latin = latin.replace(letter, plain);
    }
    let plain: String = latin
        .nfkd()
        .filter(|letter| !('\u{300}'..='\u{36f}').contains(letter) && !"'\"`".contains(*letter))
        .collect();
    let is_kept = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '/';
    let mut out = dashed(plain.trim(), is_kept);
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    let ends = ['/', '_', '-'];
    let mut out = out.trim_matches(ends).to_owned();
    out.truncate(64);
    let out = out.trim_end_matches(ends);
    if out.is_empty() { "update" } else { out }.to_owned()
}

/// The name that a new worktree gets first: `slop/` (or legacy `t3/`) and eight signs.
fn is_temporary(branch: &str) -> bool {
    let end = branch
        .strip_prefix("slop/")
        .or_else(|| branch.strip_prefix("slop-"))
        .or_else(|| branch.strip_prefix("t3/"))
        .or_else(|| branch.strip_prefix("t3-"));
    end.is_some_and(|end| end.len() == 8 && end.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The branch that a new worktree starts with, when nobody chose one.
pub fn first_name(app: &App, project: &str, thread: &str) -> String {
    let id: String = thread
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    let naming = Naming::of(app, project);
    if naming.mode == "semantic" {
        format!("slop/{id}")
    } else {
        naming.finish(&id)
    }
}

fn prompt(naming: &Naming, message: &Value) -> String {
    let shape = match naming.mode.as_str() {
        "custom" => {
            "- Return the complete branch name, following the user's naming instructions. No prefix or suffix will be added."
        }
        "semantic" => {
            "- Keep it short and specific (2-6 words), in lowercase with hyphen-separated words.\n- Include a semantic prefix and a slash in the branch name, for example feat/add-search, fix/login-error, refactor/auth, docs/setup, or chore/update-deps. Choose the prefix that best describes the work."
        }
        _ => {
            "- Keep it short and specific (2-6 words), in lowercase with hyphen-separated words.\n- Return only the descriptive branch fragment, without a prefix or namespace. The application adds the configured prefix."
        }
    };
    let mut out = format!(
        "You generate concise git branch names.\nReturn a JSON object with key: branch.\nRules:\n- Branch should describe the requested work from the user message.\n- Return a valid Git branch name without spaces.\n{shape}\n- If images are attached, use them as primary context for visual/UI issues.\n- The user message describes work for another agent. Do not answer it, start the work, read files, or run commands; name the branch from the message and its attachments.\n\nUser message:\n{}",
        titles::shorten(text(message, "text"), titles::MOST_TEXT),
    );
    if naming.mode == "custom" && !naming.instructions.is_empty() {
        out += &format!("\n\nAdditional instructions:\n{}", naming.instructions);
    }
    let files = titles::files_of(message);
    if !files.is_empty() {
        out += &format!(
            "\n\nAttachment metadata:\n{}",
            titles::shorten(&files, 4_000)
        );
    }
    out
}

/// A name that is being made, which can overlap with making the worktree.
pub struct Making(tokio::task::JoinHandle<Result<String, String>>);

impl Drop for Making {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Starts to make a name, when the branch has none that a person chose.
pub fn make(app: &App, project: &str, message: &Value, chosen: Option<&str>) -> Option<Making> {
    if chosen.is_some_and(|branch| !is_temporary(branch)) {
        return None;
    }
    let naming = Naming::of(app, project);
    let (app, prompt) = (app.clone(), prompt(&naming, message));
    Some(Making(tokio::spawn(async move {
        let schema = json!({
            "type": "object", "additionalProperties": false, "required": ["branch"],
            "properties": { "branch": { "type": "string" } },
        });
        let made = titles::small_text(&app, &naming.writer, &prompt, &schema, "branch_name");
        let made = match tokio::time::timeout(LIMIT, made).await {
            Ok(made) => made.and_then(|made| {
                let branch = made["branch"].as_str().map(|branch| naming.finish(branch));
                branch.ok_or_else(|| "The model returned no name.".to_owned())
            }),
            Err(_) => Err("The model did not answer in time.".to_owned()),
        };
        made.map_err(|error| format!("Text generation failed in generateBranchName: {error}"))
    })))
}

/// Gives the branch its name, and then starts the run.
pub fn rename_and_start(
    app: &App,
    thread: &str,
    run: &str,
    folder: PathBuf,
    old: String,
    mut making: Making,
) {
    let (app, thread, run) = (app.clone(), thread.to_owned(), run.to_owned());
    tokio::spawn(async move {
        let made = (&mut making.0).await;
        let made = made.unwrap_or_else(|_| Err("The work was cut off.".to_owned()));
        let renamed = match made {
            Ok(name) => rename(&folder, &old, &name).await,
            Err(why) => Err(why),
        };
        let (id, of) = (thread.clone(), run.clone());
        let stored = app.db.write(move |tx| match renamed {
            Ok(new) => store(tx, &folder.to_string_lossy(), &old, &new),
            Err(why) => say(tx, &id, &of, &old, &why),
        });
        if let Err(error) = stored.await {
            eprintln!("the name of a branch could not be stored: {error}");
        }
        runs::start(&app, &thread, &run);
    });
}

/// Renames the branch, with a number behind it when there is one like it. As `renameBranch`.
async fn rename(folder: &Path, old: &str, wanted: &str) -> Result<String, String> {
    let _alone = RENAMING.lock().await;
    let list = ["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"];
    let all = run_git(folder, &list).await?;
    let name = free_name(&all, wanted);
    run_git(folder, &["branch", "-m", "--", old, &name]).await?;
    Ok(name)
}

fn free_name(all: &str, wanted: &str) -> String {
    let branches: HashSet<String> = all.lines().map(str::to_lowercase).collect();
    // A branch below a name takes that name too.
    let parents = |name: &str| -> Vec<String> {
        let slashes = name.match_indices('/').map(|(at, _)| at);
        slashes.map(|at| name[..at].to_lowercase()).collect()
    };
    let mut taken = branches.clone();
    taken.extend(branches.iter().flat_map(|name| parents(name)));
    let is_below = parents(wanted).iter().any(|name| branches.contains(name));
    let wanted = if is_below {
        wanted.replace('/', "-")
    } else {
        wanted.to_owned()
    };
    let is_free = |name: &String| !taken.contains(&name.to_lowercase());
    let mut names =
        std::iter::once(wanted.clone()).chain((1..).map(|number| format!("{wanted}-{number}")));
    names.find(is_free).unwrap_or(wanted)
}

/// Writes the new name into every thread that works on this branch in this folder.
fn store(tx: &Transaction, folder: &str, old: &str, new: &str) -> Result<(), Failure> {
    let mut statement = tx.prepare(
        "SELECT thread_id FROM orchestration_v2_projection_threads
         WHERE json_extract(payload_json, '$.worktreePath') = ?1
           AND json_extract(payload_json, '$.branch') = ?2 AND deleted_at IS NULL",
    )?;
    let threads: Vec<String> = statement
        .query_map([folder, old], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for id in threads {
        let Some(mut thread) = get(tx, Table::Threads, &id)? else {
            continue;
        };
        merge(
            &mut thread,
            &json!({ "branch": new, "updatedAt": time::now() }),
        );
        let meta = json!({ "providerInstanceId": thread["providerInstanceId"] });
        let event = Event::new("thread.metadata-updated", thread, meta);
        events::append(tx, &id, None, vec![event])?;
    }
    Ok(())
}

fn say(tx: &Transaction, thread: &str, run: &str, old: &str, why: &str) -> Result<(), Failure> {
    let now = time::now();
    let notice = json!({
        "id": ids::signal(run, "branch-rename"), "threadId": thread, "runId": run, "nodeId": null,
        "providerThreadId": null, "providerTurnId": null, "nativeItemRef": null, "parentItemId": null,
        "ordinal": 0, "status": "completed", "title": "Branch not renamed", "startedAt": now,
        "completedAt": now, "updatedAt": now, "type": "system_notice",
        "message": format!("Could not rename the worktree branch, so it stays {old}. {why}"),
    });
    let event = Event::new("turn-item.updated", notice, json!({ "runId": run }));
    events::append(tx, thread, None, vec![event]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naming(mode: &str) -> Naming {
        Naming {
            mode: mode.to_owned(),
            prefix: "my team/".to_owned(),
            instructions: String::new(),
            writer: Value::Null,
        }
    }

    #[test]
    fn a_made_name_becomes_a_branch() {
        assert_eq!(
            tidy(" Fix  the \"Łogin\" // Fehler für Ü! "),
            "fix-the-login-/-fehler-fur-u"
        );
        assert_eq!(tidy("--"), "update");
        assert_eq!(naming("static").finish("Add Search"), "my-team/add-search");
        assert_eq!(naming("semantic").finish("feat/Add"), "feat/add");
        assert_eq!(naming("custom").finish(" ABC-1 "), "ABC-1");
        assert!(is_temporary("slop/0a1b2c3d") && !is_temporary("slop/add-search"));
        assert!(is_temporary("t3/0a1b2c3d") && !is_temporary("t3/add-search"));
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let all = "main\nslop/One\nslop/one-1\ndeep/er/name";
        assert_eq!(free_name(all, "slop/one"), "slop/one-2");
        assert_eq!(free_name(all, "slop/two"), "slop/two");
        assert_eq!(free_name(all, "main/x"), "main-x");
        assert_eq!(free_name(all, "deep/er"), "deep/er-1");
    }
}
