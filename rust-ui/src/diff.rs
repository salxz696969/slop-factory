//! Reads the changes that git writes down.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// Its number before and after the change, its text, and which of its letters are different.
    Text { kind: Kind, old: u32, new: u32, text: String, marks: Vec<Range<usize>> },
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
    /// How many letters the longest line has.
    pub widest: usize,
    /// How many letters each line has. Signs that are wider than a letter count twice.
    pub widths: Vec<u32>,
    /// How many rows the long lines took, and with how many letters in a row.
    pub measured: RefCell<(usize, HashMap<usize, usize>)>,
}

impl File {
    /// How many rows a line takes when `most` letters stand in one. Only a line that is longer is
    /// measured, and only once.
    pub fn rows(&self, line: usize, most: Option<usize>, measure: impl FnOnce() -> usize) -> usize {
        let width = self.widths.get(line).map_or(0, |width| *width as usize);
        let Some(most) = most.filter(|most| width > *most) else { return 1 };
        let mut measured = self.measured.borrow_mut();
        if measured.0 != most {
            *measured = (most, HashMap::new());
        }
        *measured.1.entry(line).or_insert_with(measure)
    }
}

fn letters(text: &str) -> u32 {
    text.chars().map(|letter| if letter < '\u{1100}' { 1 } else { 2 }).sum()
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
                    file.widths.push(0);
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
        let text = text.trim_end_matches('\r').replace('\t', "    ");
        let width = letters(&text);
        file.widest = file.widest.max(width as usize);
        file.widths.push(width);
        file.lines.push(Line::Text { kind, old, new, text, marks: Vec::new() });
        if kind != Kind::Added {
            old = old.saturating_add(1);
            old_left = old_left.saturating_sub(1);
        }
        if kind != Kind::Removed {
            new = new.saturating_add(1);
            new_left = new_left.saturating_sub(1);
        }
        match kind {
            Kind::Added => file.added += 1,
            Kind::Removed => file.removed += 1,
            Kind::Same => {}
        }
    }
    for file in &mut files {
        mark_words(&mut file.lines);
    }
    files
}

/// Words, spaces and single signs.
fn words(text: &str) -> Vec<&str> {
    let sort = |letter: char| if letter.is_alphanumeric() || letter == '_' { 1 } else { u8::from(letter == ' ') * 2 };
    let mut words = Vec::new();
    let mut start = 0;
    let mut before = None;
    for (place, letter) in text.char_indices() {
        let now = sort(letter);
        if place > start && (before != Some(now) || now == 0) {
            words.push(&text[start..place]);
            start = place;
        }
        before = Some(now);
    }
    if start < text.len() {
        words.push(&text[start..]);
    }
    words
}

/// Which letters of two lines are different. Nothing if the lines have little in common, because
/// then every word would be marked.
fn compare(old: &str, new: &str) -> Option<[Vec<Range<usize>>; 2]> {
    let (old, new) = (words(old), words(new));
    if old.len() > 300 || new.len() > 300 {
        return None;
    }
    // The longest row of words that both lines have, from each place to the end.
    let wide = new.len() + 1;
    let mut longest = vec![0u16; (old.len() + 1) * wide];
    for a in (0..old.len()).rev() {
        for b in (0..new.len()).rev() {
            longest[a * wide + b] = if old[a] == new[b] {
                longest[(a + 1) * wide + b + 1] + 1
            } else {
                longest[(a + 1) * wide + b].max(longest[a * wide + b + 1])
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    let mut kept = [vec![false; old.len()], vec![false; new.len()]];
    let mut same = 0;
    while a < old.len() && b < new.len() {
        if old[a] == new[b] {
            (kept[0][a], kept[1][b]) = (true, true);
            same += if old[a].trim().is_empty() { 0 } else { old[a].chars().count() };
            (a, b) = (a + 1, b + 1);
        } else if longest[(a + 1) * wide + b] >= longest[a * wide + b + 1] {
            a += 1;
        } else {
            b += 1;
        }
    }
    let letters = |words: &[&str]| {
        words.iter().filter(|word| !word.trim().is_empty()).map(|word| word.chars().count()).sum::<usize>()
    };
    if same * 3 < letters(&old).max(letters(&new)) {
        return None;
    }
    let ranges = |words: &[&str], kept: &[bool]| {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        for (word, kept) in words.iter().zip(kept) {
            let end = at + word.chars().count();
            match ranges.last_mut() {
                _ if *kept => {}
                Some(last) if last.end == at => last.end = end,
                _ => ranges.push(at..end),
            }
            at = end;
        }
        ranges
    };
    Some([ranges(&old, &kept[0]), ranges(&new, &kept[1])])
}

/// Removed lines with as many added lines after them are the same lines, changed.
fn mark_words(lines: &mut [Line]) {
    let kind = |line: Option<&Line>| match line {
        Some(Line::Text { kind, .. }) => Some(*kind),
        _ => None,
    };
    let mut at = 0;
    while at < lines.len() {
        let removed = lines[at..].iter().take_while(|line| kind(Some(line)) == Some(Kind::Removed)).count();
        let after = at + removed;
        let added = lines[after..].iter().take_while(|line| kind(Some(line)) == Some(Kind::Added)).count();
        if removed > 0 && added > 0 {
            let (before, now) = lines[at..after + added].split_at_mut(removed);
            for (before, now) in before.iter_mut().zip(now) {
                if let (Line::Text { text: old, marks: gone, .. }, Line::Text { text: new, marks: come, .. }) =
                    (before, now)
                    && let Some(marks) = compare(old, new)
                {
                    [*gone, *come] = marks;
                }
            }
        }
        at = after + added.max(usize::from(removed + added == 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_take_several_rows() {
        let file = File { widths: vec![0, 10, 11, letters("日本語")], ..File::default() };
        assert_eq!([0, 1, 2].map(|line| file.rows(line, Some(10), || 7)), [1, 1, 7]);
        assert_eq!(file.rows(2, Some(10), || panic!("it is known")), 7);
        assert_eq!(file.rows(2, None, || 7), 1);
        assert_eq!(file.rows(3, Some(5), || 2), 2);
    }

    const SAMPLE: &str = "diff --git a/src/add.ts b/src/add.ts\nindex 1..2 100644\n--- a/src/add.ts\n+++ b/src/add.ts\n@@ -3,3 +3,4 @@ fn\n one\n-two\n+2\n+--- not a header\n three\n\\ No newline at end of file\ndiff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hi\ndiff --git a/a.png b/a.png\nindex 1..2\nBinary files a/a.png and b/a.png differ\n";

    #[test]
    fn files_and_lines_are_found() {
        let files = read(SAMPLE);
        assert_eq!(files.len(), 3);
        assert_eq!((files[0].path.as_str(), files[0].added, files[0].removed), ("src/add.ts", 2, 1));
        assert_eq!(files[0].lines[0], Line::Gap("2 unmodified lines".into()));
        let added =
            Line::Text { kind: Kind::Added, old: 5, new: 5, text: "--- not a header".into(), marks: Vec::new() };
        assert_eq!(files[0].lines[4], added);
        assert_eq!((files[1].change, files[1].added), (Change::New, 1));
        assert!(files[2].binary && files[2].path == "a.png");
    }

    #[test]
    fn changed_words_are_marked() {
        let marks = |old, new| compare(old, new).unwrap().map(|marks| format!("{marks:?}"));
        assert_eq!(marks("let count = 5;", "let total = 5;"), ["[4..9]", "[4..9]"]);
        assert_eq!(marks("é = a", "é = a + b"), ["[]", "[5..9]"]);
        assert!(compare("return x", "while other { }").is_none());
    }

    #[test]
    fn unusual_names_are_read() {
        assert_eq!(path("\"a/caf\\303\\251 \\\"x\\\".txt\""), "a/café \"x\".txt");
        let renamed = read("diff --git a/x b/y\nsimilarity index 100%\nrename from x\nrename to y\n");
        assert_eq!((renamed[0].path.as_str(), renamed[0].before.as_deref()), ("y", Some("x")));
    }
}
