//! Colors for code. A small reader of words, texts and comments that is close to what the web app
//! shows for common languages, without the memory of full grammars.

use crate::theme::{self, rgb};
use eframe::egui::Color32;

/// The colors of code: on a dark window, and on a light one.
macro_rules! shades {
    ($($name:ident $dark:literal $light:literal)*) => {
        $(#[allow(non_snake_case)]
        fn $name() -> Color32 {
            let color = rgb(if crate::look::is_dark() { $dark } else { $light });
            theme::readable(color, theme::hardest_code(), 4.6)
        })*

        #[cfg(test)]
        pub fn all() -> Vec<Color32> {
            vec![$($name()),*]
        }
    };
}

shades! {
    PLAIN 0xffffff 0x1b2130
    COMMENT 0x9097b8 0x5f6780
    TEXT 0x85d0b7 0x0a6b4f
    NUMBER 0xcc859b 0xa0325c
    KEYWORD 0xbb9af7 0x7a35c4
    IMPORT 0x7dcfff 0x0a6696
    SIGN 0x89ddff 0x24606e
    FUNCTION 0x7aa2f7 0x1c55bd
    NAME 0xc0caf5 0x2f3a66
    PARAMETER 0xe87886 0xb03247
    PROPERTY 0x7dcfff 0x0a6696
    TAG 0xf7768e 0xb52a4a
    ADDED 0x55acba 0x146a78
    REMOVED 0xe0808a 0xa5303f
}

/// The colors of code by what they are for, for the editor in the page of files.
pub fn named() -> [(&'static str, Color32); 14] {
    [
        ("plain", PLAIN()),
        ("comment", COMMENT()),
        ("text", TEXT()),
        ("number", NUMBER()),
        ("keyword", KEYWORD()),
        ("import", IMPORT()),
        ("sign", SIGN()),
        ("function", FUNCTION()),
        ("name", NAME()),
        ("parameter", PARAMETER()),
        ("property", PROPERTY()),
        ("tag", TAG()),
        ("added", ADDED()),
        ("removed", REMOVED()),
    ]
}

/// One of them by its name.
pub fn named_color(name: &str) -> Color32 {
    match name {
        "comment" => COMMENT(),
        "text" => TEXT(),
        "number" => NUMBER(),
        "keyword" => KEYWORD(),
        "import" => IMPORT(),
        "sign" => SIGN(),
        "function" => FUNCTION(),
        "name" => NAME(),
        "parameter" => PARAMETER(),
        "property" => PROPERTY(),
        _ => PLAIN(),
    }
}

/// Adds a command with its colors to words that are laid out. `base` has the size and the letters.
pub fn command_into(job: &mut eframe::egui::text::LayoutJob, command: &str, base: theme::Type) {
    for (range, color, slanted) in colors(command, "sh") {
        let mut format = theme::Type { color, ..base }.format();
        format.italics = slanted;
        job.append(&command[range], 0.0, format);
    }
}

struct Language {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    keywords: &'static str,
}

const C_LIKE: Language =
    Language { line_comments: &["//"], block_comment: Some(("/*", "*/")), quotes: "\"'", keywords: "" };

fn language(name: &str) -> Option<Language> {
    let language = match name {
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "typescript" | "javascript" => Language {
            quotes: "\"'`",
            keywords: "abstract as async await break case catch class const continue debugger declare default delete do \
                       else enum extends finally for from function get if implements in infer instanceof interface is \
                       keyof let namespace new null of override private protected public readonly return satisfies set \
                       static super switch this throw true false try type typeof undefined var void while with yield",
            ..C_LIKE
        },
        "rs" | "rust" => Language {
            quotes: "\"",
            keywords: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop \
                       match mod move mut pub ref return self Self static struct super trait true type unsafe use \
                       where while",
            ..C_LIKE
        },
        "py" | "python" => Language {
            line_comments: &["#"],
            block_comment: None,
            keywords: "and as assert async await break class continue def del elif else except False finally for from \
                       global if import in is lambda None nonlocal not or pass raise return self True try while with \
                       yield",
            ..C_LIKE
        },
        "go" => Language {
            quotes: "\"'`",
            keywords: "break case chan const continue default defer else fallthrough false for func go goto if import \
                       interface map nil package range return select struct switch true type var",
            ..C_LIKE
        },
        "java" | "kt" | "kotlin" | "swift" | "cs" | "csharp" | "c" | "h" | "cpp" | "cc" | "hpp" | "c++" | "dart"
        | "php" | "scala" => Language {
            keywords: "abstract auto bool boolean break case catch char class const continue data default delete do \
                       double else enum extends extern false final finally float for foreach fun func function goto if \
                       implements import in include inline int interface internal let long namespace new nil null \
                       nullptr object operator override package private protected public readonly return sealed short \
                       signed sizeof static string struct super switch template this throw throws true try typedef \
                       typename union unsigned using val var virtual void volatile when while",
            ..C_LIKE
        },
        "yaml" | "yml" | "toml" | "ini" | "dockerfile" | "make" | "makefile" | "env" => {
            Language { line_comments: &["#"], block_comment: None, keywords: "true false null yes no", ..C_LIKE }
        }
        "json" | "jsonc" | "json5" => Language { keywords: "true false null", quotes: "\"", ..C_LIKE },
        "css" | "scss" | "less" => {
            Language { line_comments: &[], keywords: "important media supports import", ..C_LIKE }
        }
        "sql" => Language {
            line_comments: &["--"],
            keywords: "add all alter and as asc between by case create delete desc distinct drop else end exists from \
                       group having in index insert into is join left limit not null on or order primary key right \
                       select set table then union unique update values when where ADD ALL ALTER AND AS ASC BETWEEN BY \
                       CASE CREATE DELETE DESC DISTINCT DROP ELSE END EXISTS FROM GROUP HAVING IN INDEX INSERT INTO IS \
                       JOIN LEFT LIMIT NOT NULL ON OR ORDER PRIMARY KEY RIGHT SELECT SET TABLE THEN UNION UNIQUE \
                       UPDATE VALUES WHEN WHERE",
            ..C_LIKE
        },
        "html" | "xml" | "svg" | "vue" | "svelte" | "astro" => {
            Language { line_comments: &[], block_comment: Some(("<!--", "-->")), keywords: "", ..C_LIKE }
        }
        _ => return None,
    };
    Some(language)
}

/// A stretch of code in one color. `true` means slanted, as comments are.
pub type Piece = (std::ops::Range<usize>, Color32, bool);

/// Cuts code into colored pieces that follow each other without a gap.
pub fn colors(code: &str, name: &str) -> Vec<Piece> {
    let name = name.to_ascii_lowercase();
    if name == "diff" || name == "patch" {
        return diff(code);
    }
    if crate::highlight_shell::is_shell(&name) {
        return crate::highlight_shell::colors(code, &name);
    }
    let Some(language) = language(&name) else {
        return vec![(0..code.len(), PLAIN(), false)];
    };
    let markup = language.block_comment.is_some_and(|(open, _)| open == "<!--");
    let mut pieces: Vec<Piece> = Vec::new();
    let bytes = code.as_bytes();
    let mut at = 0;
    let mut depth = 0i32;
    // Whether the parentheses belong to the declaration of a function.
    let mut declares = false;
    let mut before = String::new();
    while at < bytes.len() {
        let rest = &code[at..];
        let start = at;
        if let Some((_, close)) = language.block_comment.filter(|(open, _)| rest.starts_with(open)) {
            at += rest.find(close).map_or(rest.len(), |end| end + close.len());
            add(&mut pieces, start..at, COMMENT(), true);
            continue;
        }
        if language.line_comments.iter().any(|open| rest.starts_with(open)) {
            at += rest.find('\n').unwrap_or(rest.len());
            add(&mut pieces, start..at, COMMENT(), true);
            continue;
        }
        let first = rest.chars().next().unwrap_or(' ');
        if language.quotes.contains(first) {
            at += text_end(rest, first);
            let key = matches!(name.as_str(), "json" | "jsonc" | "json5") && code[at..].trim_start().starts_with(':');
            add(&mut pieces, start..at, if key { PROPERTY() } else { TEXT() }, false);
        } else if first.is_ascii_digit() {
            at += rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_')).unwrap_or(rest.len());
            add(&mut pieces, start..at, NUMBER(), false);
        } else if first.is_alphabetic() || first == '_' || first == '$' {
            let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            at += rest.find(|c| !part(c)).unwrap_or(rest.len());
            let word = &code[start..at];
            let after = code[at..].trim_start();
            let previous = bytes[..start].last().copied();
            let color = if markup {
                match previous {
                    Some(b'<' | b'/') => TAG(),
                    _ if after.starts_with('=') => KEYWORD(),
                    _ => PLAIN(),
                }
            } else if matches!(word, "import" | "export" | "from" | "use" | "package" | "include")
                && previous != Some(b'.')
                && !language.keywords.is_empty()
            {
                IMPORT()
            } else if previous != Some(b'.') && language.keywords.split_ascii_whitespace().any(|known| known == word) {
                KEYWORD()
            } else if after.starts_with('(') {
                if matches!(before.as_str(), "function" | "fn" | "def" | "func" | "fun") {
                    declares = true;
                }
                FUNCTION()
            } else if declares
                && depth > 0
                && after.starts_with([':', ',', ')'])
                && !matches!(previous, Some(b':' | b'.'))
                && !code[..start].trim_end().ends_with(':')
            {
                PARAMETER()
            } else if previous == Some(b'.')
                || (matches!(name.as_str(), "yaml" | "yml" | "toml" | "css" | "scss") && after.starts_with([':', '=']))
            {
                PROPERTY()
            } else {
                NAME()
            };
            before = word.to_owned();
            add(&mut pieces, start..at, color, false);
        } else {
            at += first.len_utf8();
            match first {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    declares &= depth > 0;
                }
                _ => {}
            }
            // Space takes the color of what is before it, so that fewer pieces are made.
            match pieces.last_mut() {
                Some(last) if first.is_whitespace() || last.1 == SIGN() => last.0.end = at,
                _ => add(&mut pieces, start..at, if first.is_whitespace() { PLAIN() } else { SIGN() }, false),
            }
        }
    }
    pieces
}

pub fn add(pieces: &mut Vec<Piece>, range: std::ops::Range<usize>, color: Color32, slanted: bool) {
    match pieces.last_mut() {
        Some(last) if last.1 == color && last.2 == slanted => last.0.end = range.end,
        _ => pieces.push((range, color, slanted)),
    }
}

/// Where the text that starts here ends. Without an end it stops at the line, except in backticks.
fn text_end(rest: &str, quote: char) -> usize {
    let mut escaped = false;
    for (place, character) in rest.char_indices().skip(1) {
        match character {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '\n' if quote != '`' => return place,
            _ if character == quote => return place + 1,
            _ => {}
        }
    }
    rest.len()
}

fn diff(code: &str) -> Vec<Piece> {
    let mut start = 0;
    code.split_inclusive('\n')
        .map(|line| {
            let color = match line.as_bytes().first() {
                Some(b'+') => ADDED(),
                Some(b'-') => REMOVED(),
                Some(b'@') => KEYWORD(),
                _ => PLAIN(),
            };
            let range = start..start + line.len();
            start = range.end;
            (range, color, false)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color_of(code: &str, name: &str, word: &str) -> Color32 {
        let place = code.find(word).unwrap();
        colors(code, name).iter().find(|(range, ..)| range.contains(&place)).unwrap().1
    }

    #[test]
    fn typescript_has_the_colors_of_the_web_app() {
        let code = "export function add(a: number, b: number): number {\n  // sums\n  const c = \"x\";\n}";
        assert_eq!(color_of(code, "ts", "export"), IMPORT());
        assert_eq!(color_of(code, "ts", "function"), KEYWORD());
        assert_eq!(color_of(code, "ts", "add"), FUNCTION());
        assert_eq!(color_of(code, "ts", "a:"), PARAMETER());
        assert_eq!(color_of(code, "ts", "number"), NAME());
        assert_eq!(color_of(code, "ts", "// sums"), COMMENT());
        assert_eq!(color_of(code, "ts", "\"x\""), TEXT());
    }

    #[test]
    fn pieces_cover_all_code_in_every_language() {
        let samples = [
            "let ខ្មែរ = \"unfinished\nnext 'a' /* open",
            "# comment\nkey: \"va\\\"lue\" 1.5e3",
            "<a href=\"x\">é</a>",
            "",
        ];
        for name in ["ts", "rs", "py", "sh", "yaml", "json", "html", "sql", "diff", "unknown"] {
            for code in samples {
                let mut end = 0;
                for (range, ..) in colors(code, name) {
                    assert_eq!(range.start, end, "{name}: {code}");
                    end = range.end;
                }
                assert_eq!(end, code.len(), "{name}: {code}");
            }
        }
    }
}
