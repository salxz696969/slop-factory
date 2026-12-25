//! Links in replies to files of the project. A click shows the file beside the chat and starts nothing.

use crate::app::App;
use crate::shortcuts::decoded;
use crate::viewers::{View, is_markdown};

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

/// The path inside this folder, or nothing if it leads out of it.
fn inside(folder: &str, home: &str, path: &str) -> Option<String> {
    let folder = folder.replace('\\', "/");
    let folder = folder.trim_end_matches('/');
    let path = match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", home.replace('\\', "/")),
        None => path.to_owned(),
    };
    let absolute = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
    let relative = if absolute {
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
        let Some((path, line)) = file_of(link) else { return };
        let Some(path) = inside(&self.view_folder(), &self.config.home, &path) else {
            return self.say("This file is outside the project, so it is not opened here.");
        };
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
    fn only_files_of_the_project_open() {
        assert_eq!(inside("/p", "/h", "/p/src/a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(inside("D:\\Work", "", "d:/work/a.rs").as_deref(), Some("a.rs"));
        assert_eq!(inside("/p", "/h", "./src/../a.rs").as_deref(), Some("a.rs"));
        for path in ["/p2/a.rs", "../a.rs", "~/a.rs", "/p", "/etc/passwd"] {
            assert_eq!(inside("/p", "/h", path), None, "{path}");
        }
    }
}
