//! The colors of a command: the program, what it is told to do, its options, texts, variables, and the signs between.

use crate::highlight::{self, Piece};

/// The names under which a block of code says that it is for a shell.
pub fn is_shell(name: &str) -> bool {
    matches!(
        name,
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "shell" | "console" | "shellscript" | "powershell" | "ps1" | "pwsh"
    )
}

/// After these another command follows.
const BEFORE_COMMAND: [&str; 12] =
    ["if", "then", "elif", "else", "while", "until", "do", "time", "!", "{", "coproc", "[["];
const OTHER_WORDS: [&str; 9] = ["fi", "done", "esac", "}", "for", "case", "select", "function", "]]"];
const BUILT_IN: [&str; 14] = [
    "export", "local", "source", "return", "set", "unset", "shift", "exit", "declare", "readonly", "alias", "trap",
    "break", "continue",
];
/// They run the command that comes after them.
const WRAPPERS: [&str; 9] = ["sudo", "env", "xargs", "exec", "nohup", "command", "builtin", "doas", "nice"];
/// Programs whose first word says what they do.
const WITH_VERB: [&str; 34] = [
    "git",
    "gh",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "bunx",
    "deno",
    "cargo",
    "rustup",
    "go",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "brew",
    "apt",
    "apt-get",
    "dnf",
    "pip",
    "pip3",
    "uv",
    "poetry",
    "gem",
    "bundle",
    "dotnet",
    "systemctl",
    "launchctl",
    "terraform",
    "wrangler",
    "vercel",
    "make",
    "slop",
];
/// Commands inside of commands are read this far.
const DEEPEST: usize = 24;

pub fn colors(code: &str, name: &str) -> Vec<Piece> {
    let power = matches!(name, "powershell" | "ps1" | "pwsh");
    let mut reader = Reader { code, at: 0, pieces: Vec::new(), power, ends: Vec::new() };
    reader.commands(None, 0);
    reader.pieces
}

struct Reader<'a> {
    code: &'a str,
    at: usize,
    pieces: Vec<Piece>,
    /// PowerShell, where a backtick and not a backslash takes the meaning of a sign away.
    power: bool,
    /// The words that end the texts which begin on the next line, with the language of those texts.
    ends: Vec<(String, &'static str)>,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.code[self.at..]
    }

    fn take(&mut self, length: usize, color: eframe::egui::Color32) {
        if length > 0 {
            highlight::add(&mut self.pieces, self.at..self.at + length, color, false);
            self.at += length;
        }
    }

    /// Reads commands up to the sign that ends them, which stays.
    fn commands(&mut self, end: Option<char>, deep: usize) {
        // Whether the next word is a program.
        let mut command = true;
        let mut verb = false;
        let mut names = false;
        let mut loops = false;
        let mut file = false;
        let mut open = 0usize;
        let mut program = "";
        while let Some(first) = self.rest().chars().next() {
            let rest = self.rest();
            let before = self.code[..self.at].chars().next_back();
            let fresh = before.is_none_or(|it| it.is_whitespace() || "|&;()<>`".contains(it));
            if Some(first) == end && open == 0 {
                return;
            }
            match first {
                '\n' => {
                    self.space(1);
                    self.texts();
                    (command, verb, names, loops, file) = (true, false, false, false, false);
                }
                _ if first.is_whitespace() => self.space(first.len_utf8()),
                '#' if fresh => {
                    let length = rest.find('\n').unwrap_or(rest.len());
                    let color = highlight::named_color("comment");
                    highlight::add(&mut self.pieces, self.at..self.at + length, color, true);
                    self.at += length;
                }
                // The sign of the shell itself, copied with the command.
                '$' | '%' if command && rest[1..].starts_with(' ') => self.take(1, highlight::named_color("comment")),
                '\'' | '"' => {
                    self.text(first, deep);
                    // A program can have its name in quotes.
                    if fresh && !file {
                        command = false;
                    }
                    file = false;
                }
                '$' => {
                    self.variable(deep);
                    if fresh && !file {
                        command = false;
                    }
                    file = false;
                }
                '`' if !self.power => {
                    self.inside(1, '`', deep);
                    command = false;
                }
                '<' if rest.starts_with("<<") && !rest.starts_with("<<<") && !self.power => self.here(program),
                '<' | '>' => {
                    let length = rest.find(|it| !matches!(it, '<' | '>' | '&' | '|')).unwrap_or(rest.len());
                    self.take(length, highlight::named_color("sign"));
                    // `2>&1` names no file.
                    file = !rest[..length].ends_with('&');
                }
                '&' if rest.starts_with("&>") => self.take(1, highlight::named_color("sign")),
                '|' | '&' | ';' | '(' | ')' => {
                    match first {
                        '(' => open += 1,
                        ')' => open = open.saturating_sub(1),
                        _ => {}
                    }
                    self.take(1, highlight::named_color("sign"));
                    (command, verb, names, file) = (true, false, false, false);
                }
                _ => {
                    let length = self.word(rest).max(first.len_utf8());
                    let word = &rest[..length];
                    let plain = highlight::named_color("name");
                    if !fresh {
                        self.take(length, if file { highlight::named_color("property") } else { plain });
                    } else if file {
                        self.take(length, highlight::named_color("property"));
                        file = false;
                    } else if let Some(name) = assigned(word).filter(|_| command || names) {
                        self.take(name, highlight::named_color("parameter"));
                        self.take(1, highlight::named_color("sign"));
                        self.value(length - name - 1);
                    } else if word.len() > 1 && word.starts_with('-') {
                        let name = word.find('=').unwrap_or(length);
                        self.take(name, highlight::named_color("keyword"));
                        if name < length {
                            self.take(1, highlight::named_color("sign"));
                            self.value(length - name - 1);
                        }
                    } else if command && BEFORE_COMMAND.contains(&word) {
                        self.take(length, highlight::named_color("keyword"));
                        command = word != "[[";
                    } else if command && OTHER_WORDS.contains(&word) {
                        self.take(length, highlight::named_color("keyword"));
                        command = false;
                        loops = matches!(word, "for" | "case" | "select");
                    } else if loops && word == "in" {
                        self.take(length, highlight::named_color("keyword"));
                        loops = false;
                    } else if command && BUILT_IN.contains(&word) {
                        self.take(length, highlight::named_color("keyword"));
                        (command, names) = (false, true);
                    } else if command {
                        self.take(length, highlight::named_color("function"));
                        program = word.rsplit('/').next().unwrap_or(word);
                        command = WRAPPERS.contains(&word);
                        verb = WITH_VERB.contains(&program);
                    } else if std::mem::take(&mut verb)
                        && word.chars().all(|it| it.is_alphanumeric() || "-_:".contains(it))
                    {
                        self.take(length, highlight::named_color("import"));
                    } else {
                        self.value(length);
                    }
                }
            }
        }
    }

    /// Space takes the color of what is before it, so that fewer pieces are made.
    fn space(&mut self, length: usize) {
        match self.pieces.last_mut() {
            Some(last) => {
                last.0.end += length;
                self.at += length;
            }
            None => self.take(length, highlight::named_color("plain")),
        }
    }

    /// How far a word goes: up to a space or a sign, unless something takes the meaning of that away.
    fn word(&self, rest: &str) -> usize {
        let escape = if self.power { '`' } else { '\\' };
        let mut escaped = false;
        for (place, letter) in rest.char_indices() {
            if escaped {
                escaped = false;
            } else if letter == escape {
                escaped = true;
            } else if letter.is_whitespace() || "|&;<>()\"'$`".contains(letter) {
                return place;
            }
        }
        rest.len()
    }

    /// What a program is given: a number or a name.
    fn value(&mut self, length: usize) {
        let word = &self.rest()[..length];
        let number =
            word.starts_with(|it: char| it.is_ascii_digit()) && word.chars().all(|it| it.is_ascii_digit() || it == '.');
        self.take(length, highlight::named_color(if number { "number" } else { "name" }));
    }

    /// A text in quotes. Between double ones variables and commands still count.
    fn text(&mut self, quote: char, deep: usize) {
        let color = highlight::named_color("text");
        let rest = self.rest();
        if quote == '\'' {
            return self.take(rest[1..].find('\'').map_or(rest.len(), |end| end + 2), color);
        }
        self.take(1, color);
        let escape = if self.power { '`' } else { '\\' };
        while let Some(first) = self.rest().chars().next() {
            match first {
                '"' => return self.take(1, color),
                _ if first == escape => {
                    let next = self.rest().chars().nth(1).map_or(0, char::len_utf8);
                    self.take(1 + next, color);
                }
                '$' => self.variable(deep),
                '`' => self.inside(1, '`', deep),
                _ => {
                    let rest = self.rest();
                    let length = rest.find(['"', '\\', '$', '`']).unwrap_or(rest.len());
                    self.take(length.max(first.len_utf8()), color);
                }
            }
        }
    }

    /// `$name`, `${name}` or what a command says, `$(command)`.
    fn variable(&mut self, deep: usize) {
        let rest = self.rest();
        let color = highlight::named_color("parameter");
        let after = &rest[1..];
        match after.chars().next() {
            Some('(') => self.inside(2, ')', deep),
            Some('{') => self.take(rest.find('}').map_or(rest.len(), |end| end + 1), color),
            Some(sign) if "?!#@*$-".contains(sign) || sign.is_ascii_digit() => self.take(2, color),
            _ => {
                let name = after.find(|it: char| !it.is_alphanumeric() && it != '_').unwrap_or(after.len());
                self.take(1 + name, if name > 0 { color } else { highlight::named_color("name") });
            }
        }
    }

    /// A command inside of another one, with the signs around it.
    fn inside(&mut self, opens: usize, end: char, deep: usize) {
        let sign = highlight::named_color("sign");
        self.take(opens, sign);
        if deep < DEEPEST {
            self.commands(Some(end), deep + 1);
            self.take(self.rest().chars().next().map_or(0, char::len_utf8), sign);
        }
    }

    /// `<<'END'`: a text from the next line to one that says END.
    fn here(&mut self, program: &str) {
        let rest = self.rest();
        let signs = if rest.starts_with("<<-") { 3 } else { 2 };
        self.take(signs, highlight::named_color("sign"));
        let rest = self.rest();
        let space = rest.len() - rest.trim_start_matches(' ').len();
        self.space(space);
        let rest = self.rest();
        let quote = rest.chars().next().filter(|it| matches!(it, '\'' | '"'));
        let length = match quote {
            Some(quote) => rest[1..].find([quote, '\n']).map_or(rest.len(), |end| end + 2),
            None => rest.find(|it: char| it.is_whitespace() || "|&;<>()".contains(it)).unwrap_or(rest.len()),
        };
        let length = (0..=length.min(rest.len())).rev().find(|it| rest.is_char_boundary(*it)).unwrap_or(0);
        let word = rest[..length].trim_matches(['\'', '"', '\\', '\n']);
        if !word.is_empty() {
            let language = match program.trim_end_matches(|it: char| it.is_ascii_digit() || it == '.') {
                "python" => "py",
                "node" | "bun" | "deno" => "js",
                "sh" | "bash" | "zsh" | "ssh" => "sh",
                "psql" | "sqlite" | "mysql" => "sql",
                _ => "",
            };
            self.ends.push((word.to_owned(), language));
        }
        self.take(length, highlight::named_color("keyword"));
    }

    /// The texts whose ends were named on the line that is over.
    fn texts(&mut self) {
        for (word, language) in std::mem::take(&mut self.ends) {
            let rest = self.rest();
            let mut length = 0;
            let mut end = 0;
            for line in rest.split_inclusive('\n') {
                if line.trim() == word {
                    end = line.trim_end_matches('\n').len();
                    break;
                }
                length += line.len();
            }
            // A shell in a shell would be read again and again, so what is in it is a text there.
            if language.is_empty() || (language == "sh" && rest[..length].contains("<<")) {
                self.take(length, highlight::named_color("text"));
            } else {
                for (range, color, slanted) in highlight::colors(&rest[..length], language) {
                    highlight::add(&mut self.pieces, self.at + range.start..self.at + range.end, color, slanted);
                }
                self.at += length;
            }
            self.take(end, highlight::named_color("keyword"));
        }
    }
}

/// The length of the name in `NAME=value`.
fn assigned(word: &str) -> Option<usize> {
    let name = word.find('=')?;
    let letters = word[..name].strip_suffix('+').unwrap_or(&word[..name]);
    let fits = letters.chars().all(|it| it.is_ascii_alphanumeric() || it == '_');
    (fits && letters.starts_with(|it: char| !it.is_ascii_digit())).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::named_color;

    /// The words of a command with what each is, by the names of the colors.
    fn read(code: &str) -> Vec<(&str, &'static str)> {
        let names = highlight::named();
        let mut end = 0;
        let pieces = colors(code, "sh");
        for (range, ..) in &pieces {
            assert_eq!(range.start, end, "{code}");
            end = range.end;
        }
        assert_eq!(end, code.len(), "{code}");
        let name = |color| names.iter().find(|it| it.1 == color).unwrap().0;
        pieces.into_iter().map(|(range, color, _)| (code[range].trim(), name(color))).collect()
    }

    #[test]
    fn each_part_of_a_command_has_its_color() {
        // On dark the colors of an import and of a property are the same, and the first name of a color is found.
        assert_eq!(
            read("git commit -m \"Fix $NAME\" --depth=2 src/a.rs 2>&1 | head -5 # done"),
            [
                ("git", "function"),
                ("commit", "import"),
                ("-m", "keyword"),
                ("\"Fix", "text"),
                ("$NAME", "parameter"),
                ("\"", "text"),
                ("--depth", "keyword"),
                ("=", "sign"),
                ("2", "number"),
                ("src/a.rs", "name"),
                ("2", "number"),
                (">&", "sign"),
                ("1", "number"),
                ("|", "sign"),
                ("head", "function"),
                ("-5", "keyword"),
                ("# done", "comment"),
            ]
        );
        let looped = read("for f in *.rs; do A=1 sudo rm \"$f\" > /dev/null; done");
        for part in
            [("for", "keyword"), ("in", "keyword"), ("do", "keyword"), ("A", "parameter"), ("sudo rm", "function")]
        {
            assert!(looped.contains(&part), "{part:?} {looped:?}");
        }
        assert!(looped.contains(&("/dev/null", "import")) && looped.contains(&("done", "keyword")), "{looped:?}");
    }

    #[test]
    fn commands_and_texts_inside_of_a_command_are_read_too() {
        let inside = read("echo \"at $(git log -1) now\" && ls");
        assert!(inside.contains(&("git", "function")) && inside.contains(&("now\"", "text")), "{inside:?}");
        assert!(inside.contains(&("ls", "function")), "{inside:?}");
        let here = read("python3 - <<'EOF' | sort\nimport os # it's\nEOF\nls");
        assert!(here.contains(&("import", "import")) && here.contains(&("# it's", "comment")), "{here:?}");
        assert!(here.contains(&("sort", "function")) && here.contains(&("ls", "function")), "{here:?}");
    }

    #[test]
    fn nothing_that_a_person_can_write_breaks_it() {
        let deep = "$(".repeat(5000);
        let quotes = "\"$(".repeat(3000);
        let signs =
            ["", "'", "\"", "$", "${", "$(", "`", "<<", "<<'", "<<'é", "a <<X\n", "\\", "-", "=", "é=\\é", ">&", "&>"];
        for code in signs.into_iter().chain([deep.as_str(), quotes.as_str(), "echo 'ខ្មែរ' \"\\é\" $é <<é\né\né"])
        {
            read(code);
            let end: usize = colors(code, "pwsh").iter().map(|(range, ..)| range.len()).sum();
            assert_eq!(end, code.len());
        }
        assert_eq!(colors("ls", "sh")[0].1, named_color("function"));
    }
}
