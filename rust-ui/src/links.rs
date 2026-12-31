//! Links in replies to files. The viewer tries a preview before handing documents to the desktop.

use crate::app::{App, Topic};
use crate::shortcuts::{decoded, thread_of};
use crate::theme::{self, Icon, icons};
use crate::viewers::{View, is_markdown};
use eframe::egui::Color32;
use serde_json::{Value, json};

/// Marks a link for this window among those for the browser.
pub const FILE: &str = "slop-factory-file:";

/// The path in a link to a file, and the line it names. Nothing for pages, addresses and other programs.
pub fn file_of(link: &str) -> Option<(String, Option<usize>)> {
    let lower = link.to_ascii_lowercase();
    let link = ["file://", "sandbox:"]
        .iter()
        .find(|scheme| lower.starts_with(*scheme))
        .map_or(link, |scheme| &link[scheme.len()..]);
    let (path, place) = link.split_once('#').unwrap_or((link, ""));
    let digits =
        |text: &str| text.split(|letter: char| !letter.is_ascii_digit()).next().and_then(|line| line.parse().ok());
    let mut line = place.strip_prefix(['L', 'l']).and_then(digits);
    let mut path = decoded(path)?.replace('\\', "/");
    // `main.rs:12` and `main.rs:12:3` name a line too.
    for _ in 0..2 {
        let Some((before, number)) = path.rsplit_once(':') else { break };
        if number.is_empty() || !number.bytes().all(|sign| sign.is_ascii_digit() || sign == b'-') || before.len() < 2 {
            break;
        }
        line = digits(number).or(line);
        path.truncate(before.len());
    }
    let has_drive = |path: &str| path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    if path.starts_with('/') && has_drive(&path[1..]) {
        path.remove(0);
    }
    let rest = if has_drive(&path) { &path[2..] } else { &path };
    (!rest.trim_matches('/').is_empty() && !rest.contains([':', '\0'])).then_some((path, line))
}

pub fn audio(path: &str) -> bool {
    let Some((_, extension)) = path.rsplit_once('.') else { return false };
    matches!(extension.to_ascii_lowercase().as_str(), "wav" | "mp3" | "m4a" | "aac" | "flac" | "ogg" | "wma")
}

pub fn video(path: &str) -> bool {
    let Some((_, extension)) = path.rsplit_once('.') else { return false };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4" | "webm" | "mov" | "mkv" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" | "flv" | "ogv" | "m2ts" | "3gp"
    )
}

/// The sign and the color of a link, by what a click on it does. A link that opens nothing is gray.
pub fn look_of(link: &str) -> (Icon, Color32) {
    if thread_of(link).is_some() {
        (icons::MESSAGES_SQUARE, theme::link_thread())
    } else if crate::markdown::is_web(link) {
        if crate::addresses::is_own(link) {
            (icons::LAPTOP, theme::link_here())
        } else {
            (icons::GLOBE, theme::link_web())
        }
    } else if link.starts_with("mailto:") {
        (icons::MAIL_OPEN, theme::link_mail())
    } else if file_of(link).is_some() {
        if audio(link) || video(link) { (icons::PLAY, theme::primary()) } else { (icons::FILE, theme::link_file()) }
    } else {
        (icons::LINK, theme::muted())
    }
}

/// Whether a piece of code in a sentence is clearly the name of a file, such as `src/main.rs:12`.
pub fn is_file(code: &str) -> bool {
    let plain = |letter: char| letter.is_alphanumeric() || "/\\._-+@()[]:#~$".contains(letter);
    let Some((path, line)) = file_of(code).filter(|_| code.chars().all(plain)) else { return false };
    let name = path.rsplit('/').next().unwrap_or_default();
    let ends = name.rsplit_once('.').is_some_and(|(_, end)| {
        !end.is_empty() && end.len() < 12 && end.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    });
    let number = path.chars().all(|letter| letter.is_ascii_digit() || letter == '.');
    // A name alone, such as `serde.json`, is mostly something else.
    ends && !number && !code.starts_with('$') && !code.contains("...") && (path.contains('/') || line.is_some())
}

pub fn absolute(path: &str) -> bool {
    path.starts_with('/') || matches!(path.as_bytes(), [letter, b':', b'/', ..] if letter.is_ascii_alphabetic())
}

/// The one file of the project that is meant: the path itself, or one that ends with it.
fn pick(path: &str, entries: &Value) -> Option<String> {
    let files = entries.as_array().into_iter().flatten().filter(|entry| entry["kind"] != "directory");
    let files: Vec<&str> = files.filter_map(|entry| entry["path"].as_str()).collect();
    if files.contains(&path) {
        return Some(path.to_owned());
    }
    let end = format!("/{path}");
    let mut fits = files.into_iter().filter(|file| file.ends_with(&end));
    let first = fits.next()?;
    // Of several files with a folder in their name none is taken, but the best one with a bare name is.
    (!path.contains('/') || fits.next().is_none()).then(|| first.to_owned())
}

/// The path inside this folder, or nothing if it leads out of it.
pub fn inside(folder: &str, home: &str, path: &str) -> Option<String> {
    let folder = folder.replace('\\', "/");
    let has_folder = !folder.is_empty();
    let folder = folder.trim_end_matches('/');
    let path = match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", home.replace('\\', "/")),
        None => path.to_owned(),
    };
    let relative = if absolute(&path) {
        if !has_folder {
            return None;
        }
        let start = path.get(..folder.len())?;
        // Windows takes both kinds of letters for the same folder.
        let same = start == folder || (folder.as_bytes().get(1) == Some(&b':') && start.eq_ignore_ascii_case(folder));
        path[folder.len()..].strip_prefix('/').filter(|_| same)?
    } else {
        &path
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl App {
    pub fn open_file_link(&mut self, link: &str) {
        let Some((named, line)) = file_of(link) else { return };
        let folder = self.view_folder();
        let path = match inside(&folder, &self.config.home, &named) {
            Some(path) => path,
            None => {
                let named = match named.strip_prefix("~/") {
                    Some(rest) => format!("{}/{rest}", self.config.home.replace('\\', "/")),
                    None => named,
                };
                if absolute(&named) && !named.starts_with("//") {
                    return self.open_file_at(named, line);
                }
                return self.say("The file link could not be resolved.");
            }
        };
        // Agents often leave out the first folders, so the file is looked for.
        if named.starts_with(['/', '.', '~']) || named.contains(':') {
            return self.open_file_at(path, line);
        }
        let payload = json!({ "cwd": folder, "query": path, "limit": 25, "kind": "file" });
        self.ask("projects.searchEntries", payload, Topic::Named { path, line });
    }

    pub fn hear_named(&mut self, path: String, line: Option<usize>, outcome: Result<Value, String>) {
        let found = outcome.ok().and_then(|answer| pick(&path, &answer["entries"]));
        self.open_file_at(found.unwrap_or(path), line);
    }

    pub fn open_file_at(&mut self, path: String, line: Option<usize>) {
        self.viewers.full = false;
        self.open_view(View::File(path.clone()));
        if let Some(line) = line {
            if is_markdown(&path) {
                self.viewers.as_source.insert(path.clone());
            }
            self.viewers.goto = Some((path, line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_links_use_the_player() {
        let (path, _) = file_of("file:///C:/Temp/voice%20sample.WAV").unwrap();
        assert!(audio(&path));
        assert!(look_of(&path).0 == icons::PLAY);
        assert!(!audio("notes.wav.md"));
    }

    #[test]
    fn links_name_files_and_lines() {
        let found = |link: &str| file_of(link).map(|(path, line)| (path, line.unwrap_or(0)));
        let named = |path: &str, line| Some((path.to_owned(), line));
        assert_eq!(found("src/main.rs"), named("src/main.rs", 0));
        assert_eq!(found("./src/my%20file.rs#L12C5-L14"), named("./src/my file.rs", 12));
        assert_eq!(found("src/main.rs:7:3"), named("src/main.rs", 7));
        assert_eq!(found("D:\\a\\b.ts:7"), named("D:/a/b.ts", 7));
        assert_eq!(found("file:///D:/a/b.ts#L69"), named("D:/a/b.ts", 69));
        for link in ["https://a.b/c", "mailto:a@b.example", "t3-context://v1/x/y", "#part", "javascript:alert(1)", ""] {
            assert_eq!(found(link), None, "{link}");
        }
    }

    #[test]
    fn each_kind_of_link_has_its_own_color() {
        let kinds = [
            (theme::link_web(), vec!["https://a.b/c", "http://localhost.example.com", "https://github.com/a/b/pull/1"]),
            (theme::link_here(), vec!["http://localhost:5733/x", "http://127.0.0.1:80", "http://[::1]:3000"]),
            (theme::link_file(), vec!["src/main.rs:7", "D:\\a\\b.ts", "/D:/a/b.ts#L69", "My%20file.md"]),
            (theme::link_mail(), vec!["mailto:a@b.example"]),
            (theme::link_thread(), vec!["https://app.t3.codes/threads/x/y", "t3-thread://v1/x"]),
            (theme::muted(), vec!["#part", "javascript:alert(1)", ""]),
        ];
        for (color, links) in &kinds {
            for link in links {
                assert_eq!(look_of(link).1, *color, "{link}");
            }
        }
    }

    #[test]
    fn code_names_a_file_only_when_it_is_clear() {
        for file in ["src/main.rs:12", "main.rs:12-14", "D:\\a\\b.ts", "./a/b_c.txt"] {
            assert!(is_file(file), "{file}");
        }
        for other in [
            "main.rs",
            "a / b.c",
            "$HOME/a.sh",
            "https://x.y/a.rs",
            "std::fs::read",
            "and/or",
            "127.0.0.1:80",
            ".../a.rs",
        ] {
            assert!(!is_file(other), "{other}");
        }
    }

    #[test]
    fn a_path_without_its_first_folders_is_found() {
        let entries = json!([{ "path": "ui/src/a.rs", "kind": "file" }, { "path": "server/src/a.rs", "kind": "file" }]);
        assert_eq!(pick("a.rs", &entries).as_deref(), Some("ui/src/a.rs"));
        assert_eq!(pick("ui/src/a.rs", &entries).as_deref(), Some("ui/src/a.rs"));
        assert_eq!(pick("src/a.rs", &entries), None);
    }

    #[test]
    fn only_files_of_the_project_open() {
        assert_eq!(inside("/p", "/h", "/p/src/a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(inside("D:\\Work", "", "d:/work/a.rs").as_deref(), Some("a.rs"));
        assert_eq!(inside("/p", "/h", "./src/../a.rs").as_deref(), Some("a.rs"));
        for path in ["/p2/a.rs", "../a.rs", "~/a.rs", "/p"] {
            assert_eq!(inside("/p", "/h", path), None, "{path}");
        }
        assert_eq!(inside("", "/h", "/output/a.png"), None);
    }

    #[test]
    fn absolute_links_open_in_the_file_viewer() {
        let (mut app, mut wire) = crate::app::fake::window();
        app.open_file_link("C:/output/demo%20image.png");
        let (_, asked) = wire.asked("assets.createUrl");
        assert_eq!(asked["resource"]["path"], "C:/output/demo image.png");
        assert!(app.viewers.tabs.contains(&View::File("C:/output/demo image.png".into())));
        assert!(app.viewers.open_folders.is_empty());

        app.open_file_link("/output/example.rs:12");
        let (_, asked) = wire.asked("projects.readFile");
        assert_eq!(asked["relativePath"], "/output/example.rs");
        assert_eq!(app.viewers.goto, Some(("/output/example.rs".into(), 12)));
    }
}
