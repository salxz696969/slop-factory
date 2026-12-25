//! Links to files, in what agents write. They open beside the chat, and only after a click.

use crate::app::{App, Topic};
use crate::shortcuts::decoded;
use crate::viewers::View;
use eframe::egui;
use serde_json::{Value, json};

/// Marks a click on a link to a file on its way to the window.
const SCHEME: &str = "t3-file:";
/// Files without an ending that a link can name.
const BARE: [&str; 9] =
    ["Makefile", "Dockerfile", "Justfile", "Gemfile", "Procfile", "LICENSE", "README", "CHANGELOG", "CODEOWNERS"];
/// `example.com` is a page and not a file.
const WEB_ENDS: [&str; 10] = ["com", "net", "org", "io", "dev", "app", "ai", "co", "edu", "gov"];

/// A file that a text names, as it was written, and the line in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    path: String,
    line: Option<usize>,
}

fn is_absolute(path: &str) -> bool {
    let letters = path.as_bytes();
    let drive = letters.len() > 2 && letters[0].is_ascii_alphabetic() && letters[1] == b':';
    path.starts_with(['/', '\\']) || (drive && matches!(letters[2], b'/' | b'\\'))
}

/// Takes `:12`, `:12:3` and `:12-20` from the end of a path.
fn split_line(path: &str) -> (&str, Option<usize>) {
    let number = |text: &str| text.parse::<usize>().ok().filter(|number| *number > 0);
    let Some((rest, last)) = path.rsplit_once(':') else { return (path, None) };
    if let Some((from, to)) = last.split_once('-')
        && let (Some(from), Some(_)) = (number(from), number(to))
    {
        return (rest, Some(from));
    }
    let Some(last) = number(last) else { return (path, None) };
    match rest.rsplit_once(':').and_then(|(rest, line)| Some((rest, number(line)?))) {
        Some((rest, line)) => (rest, Some(line)),
        None => (rest, Some(last)),
    }
}

/// The line in `#L12`, `#L12C3` and `#L12-L20`.
fn line_of_mark(mark: &str) -> Option<usize> {
    let digits: String = mark.strip_prefix(['L', 'l'])?.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|line| *line > 0)
}

/// The last part looks like the name of a file.
fn has_file_name(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let ends = name.rsplit_once('.').is_some_and(|(_, end)| {
        !end.is_empty() && end.chars().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
    });
    ends || BARE.contains(&name)
}

/// The file that the address of a link names, if it names one.
pub fn file_of(address: &str) -> Option<Named> {
    let (address, mark) = address.split_once('#').unwrap_or((address, ""));
    let whole = match address.get(..7).filter(|start| start.eq_ignore_ascii_case("file://")) {
        Some(_) => {
            let rest = &address[7..];
            let path = rest.strip_prefix("localhost").unwrap_or(rest);
            // The address of another computer is not a file here.
            let path = path.starts_with('/').then_some(path)?;
            if is_absolute(&path[1..]) && !path[1..].starts_with('/') { &path[1..] } else { path }
        }
        None => address,
    };
    let whole = decoded(whole).unwrap_or_else(|| whole.to_owned());
    let (path, line) = split_line(&whole);
    let line = line.or(line_of_mark(mark));
    let folder = path.contains(['/', '\\']);
    let page = |end: &str| WEB_ENDS.contains(&end.to_ascii_lowercase().as_str());
    let is_page = path.starts_with("//")
        || path.contains(['?', '\n', '\0'])
        || path.chars().all(|letter| letter.is_ascii_digit() || letter == '.')
        || (!is_absolute(path) && path.contains(':'))
        || (!folder && (path.contains('@') || path.rsplit_once('.').is_some_and(|(_, end)| page(end))));
    let named = has_file_name(path) || (line.is_some() && !path.is_empty());
    (!is_page && named).then(|| Named { path: path.to_owned(), line })
}

/// The file that a piece of code in a sentence names, such as `src/main.rs:12`.
pub fn file_in_code(code: &str) -> Option<Named> {
    let plain = |letter: char| letter.is_alphanumeric() || "/\\._-+@()[]:#~$".contains(letter);
    let (path, line) = split_line(code.split('#').next()?);
    let shell = code.starts_with('$') || code.contains("...") || code.contains("://");
    // A name alone, such as `serde.json`, is mostly something else.
    let clear = path.contains(['/', '\\']) || line.is_some();
    (clear && !shell && code.chars().all(plain) && has_file_name(path)).then(|| file_of(code)).flatten()
}

/// Asks the window to open a file, after the person clicked its name.
pub fn open(ctx: &egui::Context, address: &str) {
    ctx.open_url(egui::OpenUrl::new_tab(format!("{SCHEME}{address}")));
}

pub fn wanted(address: &str) -> Option<Named> {
    let address = address.strip_prefix(SCHEME)?;
    file_of(address)
}

/// A path from `folder` on without `.` and `..`, or the whole path when it leads out of it.
fn from_folder(folder: &str, path: &str) -> String {
    let (folder, path) = (folder.replace('\\', "/"), path.replace('\\', "/"));
    let folder = folder.trim_end_matches('/');
    let whole = if is_absolute(&path) { path } else { format!("{folder}/{path}") };
    let mut parts: Vec<&str> = Vec::new();
    for part in whole.split('/') {
        match part {
            "." => {}
            ".." if parts.len() > 1 => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    let whole = parts.join("/");
    // Windows does not tell large letters from small ones.
    let drive = folder.contains(':');
    let inside = whole.get(..folder.len()).is_some_and(|start| {
        whole[folder.len()..].starts_with('/')
            && if drive { start.eq_ignore_ascii_case(folder) } else { start == folder }
    });
    if inside && !folder.is_empty() { whole[folder.len() + 1..].to_owned() } else { whole }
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

impl App {
    /// Opens a file that a text names. Agents often leave out the first folders, so it is looked for.
    pub fn open_named_file(&mut self, named: Named) {
        let folder = self.view_folder();
        let exact = is_absolute(&named.path) || named.path.starts_with(['.', '~']);
        let path = match named.path.strip_prefix("~/") {
            Some(rest) => from_folder(&folder, &format!("{}/{rest}", self.config.home)),
            None => from_folder(&folder, &named.path),
        };
        if exact {
            self.show_line(path, named.line);
            return;
        }
        let payload = json!({ "cwd": folder, "query": path, "limit": 25, "kind": "file" });
        self.ask("projects.searchEntries", payload, Topic::Named { path, line: named.line });
    }

    pub fn hear_named(&mut self, path: String, line: Option<usize>, outcome: Result<Value, String>) {
        let found = outcome.ok().and_then(|answer| pick(&path, &answer["entries"]));
        self.show_line(found.unwrap_or(path), line);
    }

    fn show_line(&mut self, path: String, line: Option<usize>) {
        if let Some(line) = line {
            self.viewers.show_source(&path);
            self.viewers.line = Some((path.clone(), line));
        }
        self.open_view(View::File(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(path: &str, line: Option<usize>) -> Option<Named> {
        Some(Named { path: path.into(), line })
    }

    #[test]
    fn files_are_told_from_pages() {
        assert_eq!(file_of("src/main.rs"), named("src/main.rs", None));
        assert_eq!(file_of("src/main.rs#L12-L20"), named("src/main.rs", Some(12)));
        assert_eq!(file_of("My%20Notes/a%23b.md:7:3"), named("My Notes/a#b.md", Some(7)));
        assert_eq!(file_of("D:\\work\\a.txt:3"), named("D:\\work\\a.txt", Some(3)));
        assert_eq!(file_of("file:///D:/work/a.txt"), named("D:/work/a.txt", None));
        assert_eq!(file_of("file:///home/me/a.txt"), named("/home/me/a.txt", None));
        for page in [
            "https://x.y/a.rs",
            "example.com",
            "me@example.org",
            "#part",
            "mailto:a@b.c",
            "file://pc/a.txt",
            "//x.y/a.js",
            "src/a.rs?x",
        ] {
            assert_eq!(file_of(page), None, "{page}");
        }
    }

    #[test]
    fn code_names_a_file_only_when_it_is_clear() {
        assert_eq!(file_in_code("src/main.rs:12"), named("src/main.rs", Some(12)));
        assert_eq!(file_in_code("main.rs:12-14"), named("main.rs", Some(12)));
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
            assert_eq!(file_in_code(other), None, "{other}");
        }
    }

    #[test]
    fn a_path_is_taken_from_the_folder_on() {
        assert_eq!(from_folder("/p/app", "/p/app/src/a.rs"), "src/a.rs");
        assert_eq!(from_folder("/p/app", "/p/application/a.rs"), "/p/application/a.rs");
        assert_eq!(from_folder("D:\\p\\App", "d:/p/app/src/a.rs"), "src/a.rs");
        assert_eq!(from_folder("/p/app", "./src/../b.rs"), "b.rs");
        assert_eq!(from_folder("/p/app", "../x/b.rs"), "/p/x/b.rs");
        let entries = json!([{ "path": "ui/src/a.rs", "kind": "file" }, { "path": "server/src/a.rs", "kind": "file" }]);
        assert_eq!(pick("a.rs", &entries).as_deref(), Some("ui/src/a.rs"));
        assert_eq!(pick("ui/src/a.rs", &entries).as_deref(), Some("ui/src/a.rs"));
        assert_eq!(pick("src/a.rs", &entries), None);
    }
}
