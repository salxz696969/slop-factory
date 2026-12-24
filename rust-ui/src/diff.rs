//! Reads the changes that git writes down.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Debug, PartialEq)]
pub enum Line {
    /// Its number before and after the change, and where its text is in the source.
    Text { kind: Kind, old: u32, new: u32, text: String },
    /// Lines left out between two places.
    Gap(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    #[default]
    Changed,
    New,
    Deleted,
    Renamed,
}

#[derive(Debug, Default)]
pub struct File {
    pub path: String,
    pub before: Option<String>,
    pub change: Change,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    pub lines: Vec<Line>,
}

/// A path as git writes it: in quotes with escapes when it has unusual letters.
fn path(text: &str) -> String {
    let Some(inner) = text.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return text.trim_end_matches('\t').to_owned();
    };
    let mut bytes = Vec::new();
    let mut letters = inner.bytes().peekable();
    while let Some(letter) = letters.next() {
        if letter != b'\\' {
            bytes.push(letter);
            continue;
        }
        match letters.next() {
            Some(first @ b'0'..=b'7') => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    if let Some(digit) = letters.next_if(|next| (b'0'..=b'7').contains(next)) {
                        value = value * 8 + u32::from(digit - b'0');
                    }
                }
                bytes.push(value as u8);
            }
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn without_side(text: &str) -> Option<String> {
    let path = path(text);
    if path == "/dev/null" {
        return None;
    }
    Some(path.strip_prefix("a/").or(path.strip_prefix("b/")).unwrap_or(&path).to_owned())
}

pub fn read(diff: &str) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    // What is left of the block of lines that was announced.
    let (mut old, mut new, mut old_left, mut new_left) = (0u32, 0u32, 0u32, 0u32);
    for line in diff.lines() {
        if old_left == 0 && new_left == 0 {
            if let Some(names) = line.strip_prefix("diff --git ") {
                // The lines below name the file for certain, except for a file without any text.
                let half = names.len() / 2;
                let name = names.get(half + 1..).and_then(without_side).unwrap_or_default();
                files.push(File { path: name, ..File::default() });
                continue;
            }
            let Some(file) = files.last_mut() else { continue };
            if line.starts_with("new file") {
                file.change = Change::New;
            } else if line.starts_with("deleted file") {
                file.change = Change::Deleted;
            } else if let Some(name) = line.strip_prefix("rename from ") {
                file.change = Change::Renamed;
                file.before = Some(path(name));
            } else if let Some(name) = line.strip_prefix("rename to ") {
                file.path = path(name);
            } else if let Some(name) = line.strip_prefix("--- ") {
                if let Some(name) = without_side(name) {
                    file.path = name;
                }
            } else if let Some(name) = line.strip_prefix("+++ ") {
                if let Some(name) = without_side(name) {
                    file.path = name;
                }
            } else if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
                file.binary = true;
            } else if let Some(rest) = line.strip_prefix("@@ -") {
                let side = |text: &str| {
                    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
                    (start.parse().unwrap_or(0), count.parse().unwrap_or(0))
                };
                let (places, about) = rest.split_once(" @@").unwrap_or((rest, ""));
                let (from, to) = places.split_once(" +").unwrap_or((places, "0"));
                let start: (u32, u32) = side(from);
                let start_new: (u32, u32) = side(to);
                if !file.lines.is_empty() || start_new.0 > 1 {
                    let hidden = start_new.0.saturating_sub(if file.lines.is_empty() { 1 } else { new });
                    let words = match hidden {
                        0 => about.trim().to_owned(),
                        1 => "1 unmodified line".into(),
                        _ => format!("{hidden} unmodified lines"),
                    };
                    file.lines.push(Line::Gap(words));
                }
                ((old, old_left), (new, new_left)) = (start, start_new);
            }
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        let (kind, text) = match line.as_bytes().first() {
            Some(b'+') => (Kind::Added, &line[1..]),
            Some(b'-') => (Kind::Removed, &line[1..]),
            Some(b'\\') => continue,
            Some(_) => (Kind::Same, line.get(1..).unwrap_or_default()),
            None => (Kind::Same, ""),
        };
        file.lines.push(Line::Text { kind, old, new, text: text.trim_end_matches('\r').to_owned() });
        if kind != Kind::Added {
            old += 1;
            old_left = old_left.saturating_sub(1);
        }
        if kind != Kind::Removed {
            new += 1;
            new_left = new_left.saturating_sub(1);
        }
        match kind {
            Kind::Added => file.added += 1,
            Kind::Removed => file.removed += 1,
            Kind::Same => {}
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/src/add.ts b/src/add.ts\nindex 1..2 100644\n--- a/src/add.ts\n+++ b/src/add.ts\n@@ -3,3 +3,4 @@ fn\n one\n-two\n+2\n+--- not a header\n three\n\\ No newline at end of file\ndiff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hi\ndiff --git a/a.png b/a.png\nindex 1..2\nBinary files a/a.png and b/a.png differ\n";

    #[test]
    fn files_and_lines_are_found() {
        let files = read(SAMPLE);
        assert_eq!(files.len(), 3);
        assert_eq!((files[0].path.as_str(), files[0].added, files[0].removed), ("src/add.ts", 2, 1));
        assert_eq!(files[0].lines[0], Line::Gap("2 unmodified lines".into()));
        let added = Line::Text { kind: Kind::Added, old: 5, new: 5, text: "--- not a header".into() };
        assert_eq!(files[0].lines[4], added);
        assert_eq!((files[1].change, files[1].added), (Change::New, 1));
        assert!(files[2].binary && files[2].path == "a.png");
    }

    #[test]
    fn unusual_names_are_read() {
        assert_eq!(path("\"a/caf\\303\\251 \\\"x\\\".txt\""), "a/café \"x\".txt");
        let renamed = read("diff --git a/x b/y\nsimilarity index 100%\nrename from x\nrename to y\n");
        assert_eq!((renamed[0].path.as_str(), renamed[0].before.as_deref()), ("y", Some("x")));
    }
}
