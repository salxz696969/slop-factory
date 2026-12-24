//! Finds files by name and by what is in them. Files that Git ignores are left out, as are links.

use crate::media;
use crate::paths;
use crate::registry::{Call, Outcome, Registry};
use crate::rpc::failed;
use globset::{GlobBuilder, GlobMatcher};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const MAX_ENTRIES: usize = 25_000;
/// Someone who types a name asks again for each letter.
const FRESH: Duration = Duration::from_secs(5);
const KEEP: Duration = Duration::from_secs(60);
const MAX_FILE: u64 = 10 * 1024 * 1024;
const MAX_IN_FILE: usize = 100;
const MAX_LINE: usize = 512;
const SEARCH_TIME: Duration = Duration::from_secs(3);

struct Entry {
    path: String,
    is_folder: bool,
    changed: SystemTime,
}

struct List {
    entries: Vec<Entry>,
    truncated: bool,
}

type Lists = HashMap<PathBuf, (Instant, Arc<List>)>;
static LISTS: Mutex<Option<Lists>> = Mutex::new(None);

pub fn register(registry: &mut Registry) {
    registry.method("projects.searchEntries", "filesystem:read", entries);
    registry.method("projects.searchContents", "filesystem:read", contents);
}

/// The files and folders of a project, newest first.
fn list(cwd: &str) -> Option<(PathBuf, Arc<List>)> {
    let root = paths::real(&paths::tidy(&paths::from_client(cwd)))?;
    if !root.is_dir() || paths::is_network(cwd) != paths::is_network(&root.to_string_lossy()) {
        return None;
    }
    let mut held = LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    let lists = held.get_or_insert_default();
    lists.retain(|_, (read, _)| read.elapsed() < KEEP);
    if let Some((read, list)) = lists.get(&root)
        && read.elapsed() < FRESH
    {
        return Some((root, list.clone()));
    }
    drop(held);
    let list = Arc::new(walk(&root));
    let mut held = LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    held.get_or_insert_default()
        .insert(root.clone(), (Instant::now(), list.clone()));
    Some((root, list))
}

fn walk(root: &Path) -> List {
    let walk = ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in walk.flatten().filter(|entry| entry.depth() > 0) {
        let Some(kind) = entry
            .file_type()
            .filter(|kind| kind.is_dir() || kind.is_file())
        else {
            continue;
        };
        if entries.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(path) = entry.path().strip_prefix(root) else {
            continue;
        };
        let changed = entry.metadata().ok().and_then(|info| info.modified().ok());
        entries.push(Entry {
            path: path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
            is_folder: kind.is_dir(),
            changed: changed.unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
    entries.sort_by(|one, other| {
        let order = |entry: &Entry| (entry.is_folder, std::cmp::Reverse(entry.changed));
        order(one)
            .cmp(&order(other))
            .then_with(|| one.path.cmp(&other.path))
    });
    List { entries, truncated }
}

fn shown(entry: &Entry) -> Value {
    let kind = if entry.is_folder { "directory" } else { "file" };
    json!({ "path": entry.path, "kind": kind })
}

fn no_folder(tag: &str, cwd: &str, more: Value) -> Value {
    let mut error = json!({
        "_tag": tag, "cwd": cwd, "failure": "workspace_root_not_found",
        "normalizedCwd": cwd, "message": format!("Workspace root does not exist: {cwd}"),
    });
    if let (Some(error), Value::Object(more)) = (error.as_object_mut(), more) {
        error.extend(more);
    }
    failed(error)
}

/// The whole project at once.
pub async fn all(cwd: String) -> Result<Result<String, Value>, crate::db::Failure> {
    let answer = tokio::task::spawn_blocking(move || {
        let (_, list) =
            list(&cwd).ok_or_else(|| no_folder("ProjectListEntriesError", &cwd, Value::Null))?;
        let mut entries: Vec<&Entry> = list.entries.iter().collect();
        entries.sort_by(|one, other| one.path.cmp(&other.path));
        let entries: Vec<_> = entries.into_iter().map(shown).collect();
        Ok(json!({ "entries": entries, "truncated": list.truncated }).to_string())
    });
    Ok(answer.await?)
}

/// A query with `*` in it: every such word must fit, and the rest is searched as usual.
fn globs(query: &str) -> (String, Vec<GlobMatcher>) {
    let mut globs = Vec::new();
    let plain: Vec<&str> = query
        .split_whitespace()
        .filter(|word| {
            let glob = word.contains(['*', '?'])
                && GlobBuilder::new(word)
                    .case_insensitive(true)
                    .literal_separator(word.contains('/'))
                    .build()
                    .map(|glob| globs.push(glob.compile_matcher()))
                    .is_ok();
            !glob
        })
        .collect();
    (plain.join(" "), globs)
}

fn find<'a>(entries: impl Iterator<Item = &'a Entry>, query: &str) -> Vec<&'a Entry> {
    let query = query
        .trim()
        .trim_start_matches("./")
        .trim_start_matches('@');
    let (query, globs) = globs(query);
    fn name(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or(path)
    }
    let fits = |entry: &&Entry| {
        globs
            .iter()
            .all(|glob| glob.is_match(&entry.path) || glob.is_match(name(&entry.path)))
    };
    let entries = entries.filter(fits);
    if query.is_empty() {
        return entries.collect();
    }
    let pattern = Pattern::parse(
        // These signs have a meaning of their own to the matcher.
        &query.replace(['\\', '^', '$', '\'', '!'], ""),
        CaseMatching::Ignore,
        Normalization::Smart,
    );
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buffer = Vec::new();
    let mut found: Vec<(u32, &Entry)> = entries
        .filter_map(|entry| {
            let whole = pattern.score(Utf32Str::new(&entry.path, &mut buffer), &mut matcher)?;
            // The name counts more than the folders above it.
            let own = Utf32Str::new(name(&entry.path), &mut buffer);
            let own = pattern.score(own, &mut matcher).unwrap_or(0);
            Some((whole + own, entry))
        })
        .collect();
    found.sort_by_key(|(score, entry)| (std::cmp::Reverse(*score), entry.path.len()));
    found.into_iter().map(|(_, entry)| entry).collect()
}

async fn entries(call: Call) -> Outcome {
    let (cwd, query) = (call.text("cwd"), call.text("query"));
    let limit = call.payload["limit"].as_u64().unwrap_or(50) as usize;
    let kind = call.payload["kind"]
        .as_str()
        .map(|kind| kind == "directory");
    let only_images = call.payload["imageOnly"] == true;
    let answer = tokio::task::spawn_blocking(move || {
        let more = json!({ "queryLength": query.len(), "limit": limit });
        let (_, list) =
            list(&cwd).ok_or_else(|| no_folder("ProjectSearchEntriesError", &cwd, more))?;
        let wanted = list.entries.iter().filter(|entry| {
            let image = || {
                !entry.is_folder
                    && (media::is_image(&entry.path)
                        || [".svg", ".icns"].contains(&&*paths::ending(&entry.path)))
            };
            kind.is_none_or(|folder| folder == entry.is_folder) && (!only_images || image())
        });
        let found = find(wanted, &query);
        let entries: Vec<_> = found.iter().take(limit).map(|entry| shown(entry)).collect();
        let truncated = list.truncated || found.len() > limit;
        Ok(json!({ "entries": entries, "truncated": truncated }).to_string())
    });
    Ok(answer.await?)
}

struct Wanted {
    pattern: Regex,
    whole_word: bool,
}

impl Wanted {
    /// The pattern, and what is wrong with it if it is then searched as plain text.
    fn new(query: &str, regex: bool, exact_case: bool, whole_word: bool) -> (Self, Option<String>) {
        let case = if exact_case { "" } else { "(?i)" };
        let build = |text: &str| {
            RegexBuilder::new(&format!("{case}{text}"))
                .size_limit(4 * 1024 * 1024)
                .build()
        };
        let plain = || build(&regex::escape(query)).expect("an escaped text is a good pattern");
        let (pattern, error) = match regex.then(|| build(query)) {
            Some(Ok(pattern)) => (pattern, None),
            Some(Err(error)) => (plain(), Some(error.to_string())),
            None => (plain(), None),
        };
        let wanted = Wanted {
            pattern,
            whole_word,
        };
        (wanted, error)
    }

    fn ranges(&self, line: &str) -> Vec<(usize, usize)> {
        let is_word =
            |sign: Option<char>| sign.is_some_and(|sign| sign.is_alphanumeric() || sign == '_');
        let whole = |start: usize, end: usize| {
            let found = &line[start..end];
            let joined =
                |inside: Option<char>, outside: Option<char>| is_word(inside) && is_word(outside);
            !joined(found.chars().next(), line[..start].chars().next_back())
                && !joined(found.chars().next_back(), line[end..].chars().next())
        };
        self.pattern
            .find_iter(line)
            .map(|found| (found.start(), found.end()))
            .filter(|(start, end)| start < end && (!self.whole_word || whole(*start, *end)))
            .collect()
    }

    /// The lines of one file that match, as the app shows them: positions count as in JavaScript.
    fn in_file(&self, root: &Path, path: &str) -> Vec<Value> {
        let file = root.join(path);
        if crate::review::is_binary(path)
            || !std::fs::symlink_metadata(&file)
                .is_ok_and(|info| info.is_file() && info.len() <= MAX_FILE)
        {
            return Vec::new();
        }
        let Ok(bytes) = std::fs::read(&file) else {
            return Vec::new();
        };
        if bytes[..bytes.len().min(8192)].contains(&0) {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&bytes);
        // Most files have nothing, which one look at the whole text tells.
        if !self.pattern.is_match(&text) {
            return Vec::new();
        }
        let units = |text: &str| text.encode_utf16().count();
        text.lines()
            .enumerate()
            .filter_map(|(at, line)| {
                let mut ranges = self.ranges(line);
                let end = line.char_indices().map(|(at, _)| at).nth(MAX_LINE).unwrap_or(line.len());
                let line = &line[..end];
                let any = !ranges.is_empty();
                ranges.retain(|(_, range_end)| *range_end <= end);
                let ranges: Vec<_> = ranges
                    .iter()
                    .map(|(start, end)| json!({ "start": units(&line[..*start]), "end": units(&line[..*end]) }))
                    .collect();
                any.then(|| {
                    json!({ "path": path, "lineNumber": at + 1, "lineContent": line, "matchRanges": ranges })
                })
            })
            .take(MAX_IN_FILE)
            .collect()
    }
}

/// Searches with a few threads and keeps the order of the files.
fn search(root: &Path, files: &[&Entry], wanted: &Wanted, limit: usize) -> (Vec<Value>, bool) {
    let start = Instant::now();
    let (next, count) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || {
        let mut found = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let done = count.load(Ordering::Relaxed) > limit || start.elapsed() > SEARCH_TIME;
            let Some(file) = files.get(at).filter(|_| !done) else {
                return (found, at < files.len());
            };
            let matches = wanted.in_file(root, &file.path);
            if !matches.is_empty() {
                count.fetch_add(matches.len(), Ordering::Relaxed);
                found.push((at, matches));
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, |count| count.get().clamp(1, 4));
    let parts: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .filter_map(|thread| thread.join().ok())
            .collect()
    });
    let stopped = parts.iter().any(|(_, stopped)| *stopped);
    let mut found: Vec<_> = parts.into_iter().flat_map(|(found, _)| found).collect();
    found.sort_by_key(|(at, _)| *at);
    let mut matches: Vec<_> = found.into_iter().flat_map(|(_, matches)| matches).collect();
    let truncated = stopped || matches.len() > limit;
    matches.truncate(limit);
    (matches, truncated)
}

async fn contents(call: Call) -> Outcome {
    let (cwd, query) = (call.text("cwd"), call.text("query"));
    let on = |name: &str| call.payload[name] == true;
    let limit = call.payload["limit"].as_u64().unwrap_or(100) as usize;
    if query.is_empty() || query.len() > 4096 {
        return Err("the text to search for is empty or too long".into());
    }
    let (wanted, error) = Wanted::new(&query, on("useRegex"), on("caseSensitive"), on("wholeWord"));
    let answer = tokio::task::spawn_blocking(move || {
        let more = json!({ "queryLength": query.len(), "limit": limit });
        let (root, list) =
            list(&cwd).ok_or_else(|| no_folder("ProjectSearchContentsError", &cwd, more))?;
        let files: Vec<_> = list
            .entries
            .iter()
            .filter(|entry| !entry.is_folder)
            .collect();
        let (matches, truncated) = search(&root, &files, &wanted, limit);
        let mut answer = json!({ "matches": matches, "truncated": truncated || list.truncated });
        if let Some(error) = error {
            answer["regexFallbackError"] = error.into();
        }
        Ok(answer.to_string())
    });
    Ok(answer.await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str) -> Entry {
        Entry {
            path: path.into(),
            is_folder: !path.contains('.'),
            changed: SystemTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn puts_the_file_with_that_name_first() {
        let list: Vec<_> = [
            "docs/reading-map.md",
            "src/a.ts",
            "README.md",
            "src",
            "app/[id]/x.tsx",
        ]
        .into_iter()
        .map(entry)
        .collect();
        let names = |query: &str| -> Vec<&str> {
            find(list.iter(), query)
                .iter()
                .map(|entry| entry.path.as_str())
                .collect()
        };
        assert_eq!(names("readme")[0], "README.md");
        assert_eq!(names("reame"), ["README.md"]);
        assert_eq!(names("*.ts"), ["src/a.ts"]);
        assert_eq!(names("src/*"), ["src/a.ts"]);
        assert_eq!(names("[id]"), ["app/[id]/x.tsx"]);
        assert_eq!(names("./src/a"), ["src/a.ts"]);
        assert_eq!(names("").len(), 5);
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn finds_text_and_says_where_it_is() {
        let ranges = |query: &str, regex, exact, whole, line: &str| {
            Wanted::new(query, regex, exact, whole).0.ranges(line)
        };
        let line = "Foo \"foo\" fooBar foo-x";
        assert_eq!(ranges("foo", false, false, false, line).len(), 4);
        assert_eq!(ranges("foo", false, true, true, line), [(5, 8), (17, 20)]);
        assert_eq!(
            ranges("fo+\\b", true, true, false, line),
            [(5, 8), (17, 20)]
        );
        assert_eq!(ranges("x*", true, true, false, line), [(21, 22)]);
        let (wanted, error) = Wanted::new("(", true, false, false);
        assert_eq!(wanted.ranges("f(x)"), [(1, 2)]);
        assert!(error.unwrap().ends_with("error: unclosed group"));
    }

    #[test]
    fn leaves_out_what_git_ignores() {
        let root = std::env::temp_dir().join(crate::time::uuid());
        for folder in [".git", "ignored", "src"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for (file, text) in [
            (".gitignore", "ignored/\n*.log\n"),
            ("ignored/a.txt", "needle"),
            ("b.log", "needle"),
            (".git/c", "needle"),
            ("src/d.txt", "é needle\r\nneedle"),
            ("e.bin", "needle\0"),
        ] {
            std::fs::write(root.join(file), text).unwrap();
        }
        let list = walk(&root);
        let mut names: Vec<_> = list
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, [".gitignore", "e.bin", "src", "src/d.txt"]);
        let files: Vec<_> = list
            .entries
            .iter()
            .filter(|entry| !entry.is_folder)
            .collect();
        let wanted = Wanted::new("needle", false, true, false).0;
        let (found, truncated) = search(&root, &files, &wanted, 10);
        assert!(!truncated);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["lineContent"], "é needle");
        assert_eq!(found[0]["matchRanges"], json!([{ "start": 2, "end": 8 }]));
        assert!(search(&root, &files, &wanted, 1).1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
