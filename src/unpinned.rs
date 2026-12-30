//! Packages that a script or a workflow fetches without a fixed version. No manifest names them, so nobody sees an
//! update, and the next run can fetch other code.

use std::borrow::Cow;

use crate::{
    GITHUB, Kind, Tracked, digest, hash, is_comment,
    more::{LINE_ENDS, unescaped},
    piece::LIMIT,
    quotes::code,
    words,
};

// A name with the tag of the newest version. In a program it is an argument in quotes, or a part of a command.
pattern!(NEWEST, r#"(?:^|[\s"'`=])((?:@[\w.-]+/)?\w[\w./-]*@latest)(?:$|[\s"'`,;)\]])"#);
pattern!(ARGUMENT, r#"(?:^|[^"'`])["'`](?:@[\w.-]+/)?\w[\w./-]*@latest["'`]|["'`](?:npx|bunx|npm|pnpm|yarn|go|uvx)\s"#);
pattern!(EXPRESSION, r"\$\{\{.*?\}\}");
pattern!(BRANCH, r"(?:\bgo\s+(?:install|run|get)\s.*?|^\s*(?:-\s*)?uses:\s*)([\w][\w./-]*@(?:main|master|HEAD))\b");
pattern!(PIPED, r"\b(?:curl|wget)\s[^|;&]*\|\s*(?:sudo\s+(?:-\w+\s+)*)?(?:/bin/|env\s+)?(?:ba|z|da)?sh\b");
// The two halves of it, for a line end between them and for other programs. An interpreter runs what it reads when its
// command ends there, or names a dash as the program.
pattern!(DOWNLOAD, r"(?-u:\b)(?:curl|wget)\s(?:[^|;&]|>&|&>)*\|&?(?:\s*tee\s[^|;&]*\|)*");
// The same with a text in quotes that has such a sign, or with a program between them that unpacks what it reads.
pattern!(
    MORE_DOWNLOAD,
    r#"(?-u:\b)(?:curl|wget)\s(?:[^|;&"']|>&|&>|\\[|;&]|"[^"]*"|'[^']*')*\|&?(?:\s*(?:tee|cat|sed|tr|base64|gunzip|gzip|zcat|unxz|xz|bunzip2|bzip2|zstd)(?-u:\b)(?:[^|;&"']|"[^"]*"|'[^']*')*\|)*"#
);
pattern!(
    RUNS_INPUT,
    r#"^\s*((?:sudo\s+(?:-u\s+\w+\s+|-\w+\s+)*)?(?:(?:[\w./]*/)?env\s+)?(?:timeout\s+(?:(?:-\S+|[\d.]+\w*)\s+)+)?(?:\w+=[^\s|;&"']*\s+)*(?:[\w./]*/)?(?:(?:ba|z|da|k)?sh(?-u:\b)|(?:python[\d.]*|perl|node|ruby|php)(?:\s+-[BEISbdisuvw]+)*(?:\s+["']?(?:-|/dev/stdin)(?:(["'])|\s|$)|\s*(?:$|[;&|)>#"'`]|\d>))))"#
);
// The same behind more words, in brackets or in quotes, and only when the name of the shell ends there.
pattern!(
    MORE_RUNS,
    r#"^\s*((?:[({]\s*)?(?:sudo\s+(?:-u\s+\w+\s+|-[^\s|;&]+\s+)*|(?:[\w./]*/)?env\s+|command\s+(?:-p\s+)*|(?:timeout|nice|nohup|exec)\s+(?:(?:-[^\s|;&]+|[\d.]+\w*)\s+)*|\w+=[^\s|;&"']*\s+)*["']?(?:[\w./]*/)?(?:(?:ba|z|da|k)?sh(?:$|[\s;&|)<>#"'`\\$])|(?:python[\d.]*|perl|node|ruby|php)(?:\s+-[BEISbdisuvw]+)*(?:\s+["']?(?:-|/dev/stdin)(?:(["'])|\s|$)|\s*(?:$|[;&|)>#"'`]|\d>))))"#
);
// A shell with a script of its own in quotes, for which the download is only data.
pattern!(OWN_SCRIPT, r#"^(?:\s+-[a-z]+(?:\s+pipefail)?)*?\s+-[a-z]*c\s+(?:'[^']*'|"[^"]*")(?:$|[\s;&|)}>])"#);
// What can run the download again, in that script or after it: a program that runs code, another script or an option that
// starts a program. A text that the shell makes first can be each of them, and so can a script that is a variable.
pattern!(
    RUNS_AGAIN,
    r#"(?:\b|_)(?:r?ba|z|da|mk|k|a|c|tc|fi|s)?sh\b|\b(?:eval|source|exec|xargs|parallel|su|at|batch|env|python[\d.]*|node|perl|ruby|php|lua|awk)\b|[\\`]|[$<>]\(|\(\(|<<<|-\w*c\s+"\s*\$|[\s;&|"'(]\.{1,2}/|[;&|"'(]\s*\.\s|\btar\b(?:\s+\w*[IF]|.*\s-(?:\w*[IF]|-(?:to|us|ch|rs|ne|in)))|\s--co"#
);
// The same, where the shell takes the download as its script.
pattern!(
    TAKEN,
    r#"(?:\b(?:(?:ba|z|da)?sh|source)|(?:^|[\s;&|])\.)\s+(?:-\w+\s+)*<\(\s*(?:curl|wget)\s[^)]*\)|\b(?:(?:ba|z|da)?sh\s+(?:-\w+\s+)*?-\w*c|eval)\s+["']?(?:\$\(|`)\s*(?:curl|wget)\s[^)`]*[)`]"#
);
pattern!(
    MORE_TAKEN,
    r#"\b(?:ksh|python[\d.]*|perl|node|ruby|php)\s+(?:-\w+\s+)*(?:<\(\s*(?:curl|wget)\s[^)]*\)|-\w*[cer]\s+["']?(?:\$\(|`)\s*(?:curl|wget)\s[^)`]*[)`])"#
);
// The same in PowerShell.
pattern!(
    INVOKED,
    r"(?i)\b(?:iwr|irm|invoke-(?:webrequest|restmethod))\s+[^\s|;][^|;]*\|\s*(?:iex|invoke-expression)\b"
);
pattern!(INVOKES, r"(?i)\b(?:iex|invoke-expression)[\s(][^|;]*?(?:\b(?:iwr|irm)|invoke-\w+t|downloadstring\()[^|;)]*");
// Another shell cannot run it, so a script only tells a user of Windows what to do.
pattern!(POWERSHELL, r"^\s*(?:(?:exec|then|else|do|sudo)\s+)*(?:[^\s\x22]*/)?(?:powershell|pwsh)(?:\.exe)?\s");
pattern!(
    INSTALL,
    r"\b(?:(pip3?|pipx|uv\s+pip|uv\s+tool)\s+(?:install|run)|(uvx)|(npm)\s+(?:install|i|add)\s+(?:[^\s|;&#>]+\s+)*?(?:-g|--global)|(npx|bunx|pnpm\s+dlx|yarn\s+dlx|npm\s+exec)|(cargo)\s+install|(gem)\s+install)\s+([^|;&#>]*)"
);
pattern!(RUNS, r"^(?:pipx|uv\s+tool)\s+run\s");
pattern!(NAME, r"^@?[A-Za-z][\w./-]*(?:\[[\w,-]+\])?(?:[<>~!]=?[\w.,<>=*]*)?$");
// A line of YAML that is whole: a key, an entry of a list or both, with a value that ends in the line. The second group
// starts a text in the next lines.
pattern!(
    PLAIN,
    r#"(?x)^\ *(?:-\ +)*(?:
        ("[\w.-]+"|'[\w.-]+'|[\w./-]+)\ *:(?:\ +(?:
            ([|>][-+\d]*) | "[^"\\]*" | '[^']*' | \[(?:[^\[\]{}"'\#]|"[^"\\]*"|'[^']*')*\] | \{(?:[^\[\]{}"'\#]|"[^"\\]*"|'[^']*')*\} | [^\s"'\[\]{}|>&*!%@`?,\#-][^\#]* | -[^\s\#][^\#]*
        ))?
        | "[^"\\]*" | '[^']*' | [^\s"'\[\]{}|>&*!%@`?,:\#-](?:[^:\#]|:[^\s\#])*
        | - | ---
    )\ *(?:\#.*)?$"#
);
// A package from an address without a digit, so without a commit and a version.
pattern!(ADDRESS, r"^(?:git\+(?:https?|ssh)://[^/]+/[^@$]*(?:@[^\d$]*)?|https?://[^$\d]*\.(?:whl|zip|tar\.gz))$");
// Options that take the next word, and options that say where the version comes from.
pattern!(
    WITH_VALUE,
    r"^(?:--(?:target|prefix|root|python|index-url|extra-index-url|registry|features|with|cache-dir)|-[tipFre]|--requirements?|--editable)$"
);
pattern!(
    HELD,
    r"(?:^|\s)(?:-c|--constraint|--require-hashes|--no-install|--offline|--no-index|--version|-v\s+\d\S*|--path|--git|--from|--package=\S+@\d\S*|@)(?:[\s=]|$)"
);
pattern!(SAID, r"^\s*(?:-\s*)?(?:(?:name|description):|(?:run:\s*)?(?:echo|printf|die|log|warn|fail)\b)");

// One of these is in each line that `on_line` finds something in.
pattern!(FETCHES, r"@(?:latest|main|master|HEAD)|curl|wget|pip|uv|np[mx]|bunx|yarn|cargo|gem|(?i:irm|iwr|iex|invoke-)");

// An expression that is only a text.
pattern!(LITERAL, r"\$\{\{\s*'([^']*)'\s*\}\}");

// A value in which YAML reads an escape, or a comma as an end.
pattern!(VALUE, r#"^\s*(?:-\s+)*(?:["']?[\w-]+["']?\s*:\s*(?:[&!]\S*\s+)*)?(["\[{])"#);

// A command in quotes, as YAML allows.
pattern!(QUOTED, r#"^[-\s{]*run:\s+(?:"((?:[^"\\]|\\.)*)"|'((?:[^']|'')*)')[\s},]*$"#);

// A text that a variable gets. The shell runs no command in it.
pattern!(
    TEXT,
    r#"^\s*(?:(?:export|local|readonly|declare)\s+(?:-\w+\s+)*)?[A-Za-z_]\w*\+?=(?:"(?:[^"\\`$]|\\.|\$[^("])*\$?"|'[^']*')"#
);
// A comment, or a text that is only shown, at the end of a line. Before it nothing starts a text that could hold it.
pattern!(SHOWN, r#"^([^"'`\\{]*?)(?:(?:;|&&|\|\|)\s*echo\s+(?:"[^"`$\\]*"|'[^']*')\s*|\s#.*)$"#);
pattern!(HERE, r#"<<-?\s*(?:(\w+)|"(\w+)"|'(\w+)')"#);
// The same with each word that is whole, and a key of YAML, after which no such text can follow in the next lines.
pattern!(ANY_HERE, r#"<<-?\s*(?:([^\s;&|()<>"'\\$`]+)|"([^"\\$`]+)"|'([^']+)')(?:[\s;&|()<>]|$)"#);
pattern!(KEY, r"^\s*(?:-\s+)*[\w-]+:\s");
// These only write what they read, and nothing else in the line may run it.
pattern!(WRITES, r"(?:^|[\s(])(?:cat|tee)\s[^;&|]*<<");
// The start of a comment.
pattern!(NOTE, r"[\s;&|()]#");
pattern!(ESCAPED, r"\\.");
// The same where it goes to the user.
pattern!(SAYS, r"(?:^|[\s(])cat\s(?:[^;&|]|>&2)*<<");
pattern!(READER, r"\|\s*(?:tee|cat|sed|grep)\s");
pattern!(
    MAY_RUN,
    r"(?:\b|_)(?:ba|z|da|k|s)?sh\b|\b(?:eval|source|exec|xargs|su|at|python\d*|node|perl|ruby)\b|#|<\(|>\(|\(\(|<<<"
);

/// No honest line has so many commands, and no honest workflow so many that only the text of a line shows.
const MANY: usize = 50;

/// Follows a shell script over its lines, to leave out the texts in it.
#[derive(Default)]
struct Texts {
    /// The word that ends the here-document, whether the shell looks for commands in it, and the column of its first line.
    here: Option<(String, bool, usize)>,
    /// What stood in it. Without an end it is no text.
    held: Vec<(usize, String)>,
    /// Whether some line before could start a text that this does not follow.
    unsure: bool,
    /// Whether to follow also what version 2.5.0 does not.
    wide: bool,
}

impl Texts {
    /// Whether the line belongs to a here-document that is only written somewhere.
    fn holds(&mut self, number: usize, line: &str) -> bool {
        let Some((end, open, column)) = &self.here else { return false };
        let text = line.trim();
        if text == end {
            (self.here, self.held) = (None, Vec::new());
            return true;
        }
        // The shell does not run what has a backslash before it.
        let bare = if self.wide { ESCAPED.replace_all(text, "") } else { text.into() };
        let left = !text.is_empty() && line.len() - line.trim_start().len() < *column;
        let goes_on = self.wide && bare.ends_with("$\\");
        if left || (*open && (goes_on || bare.contains("$(") || bare.contains('`'))) {
            (self.here, self.unsure) = (None, true);
            return false;
        }
        self.held.push((number, line.to_owned()));
        true
    }

    /// The line without the text that it gives to a variable.
    fn without<'a>(&mut self, line: &'a str, yaml: bool) -> &'a str {
        let bare = code(line);
        if !self.unsure
            && let [op] = &(if self.wide { &ANY_HERE } else { &HERE }).captures_iter(line).collect::<Vec<_>>()[..]
            && bare.matches("<<").count() == 1
            && (WRITES.is_match(&bare) || self.wide && SAYS.is_match(&bare))
            && !(self.wide && yaml && KEY.is_match(line))
            && !MAY_RUN.is_match(line)
            && bare.matches('|').count() == READER.find_iter(&bare).count()
        {
            let word = op.iter().skip(1).flatten().next().map_or("", |word| word.as_str());
            let column = if yaml { line.len() - line.trim_start().len() } else { 0 };
            self.here = Some((word.to_owned(), op.get(1).is_some(), column));
        } else {
            self.unsure |= bare.contains("<<") || bare.replace("\"\"", "").contains(['"', '\'']);
        }
        if self.unsure { line } else { TEXT.find(line).map_or(line, |text| &line[text.end()..]) }
    }
}

/// A command that no pattern reads. Another text in it is another item.
fn too_long(command: &str) -> String {
    format!("a command too long to read {:016x}", hash(command))
}

/// Whether `DOWNLOAD` finds the whole text.
fn is_plain(download: &str) -> bool {
    DOWNLOAD.find(download).is_some_and(|known| known.len() == download.len())
}

/// Whether the shell at the start of `text` runs a script of its own that does not run the download.
fn has_own_script(shell: &regex::Captures, text: &str) -> bool {
    // The pattern of a shell takes the sign after its name too.
    let rest = &text[text[..shell[0].len()].trim_end().len()..];
    OWN_SCRIPT.is_match(rest) && !RUNS_AGAIN.is_match(rest)
}

/// The start of the item of a download that only the newer patterns read.
const MARK: &str = "run: ";

/// The item of a download and of the program at the start of `text` that runs it. One that only the newer patterns read has a
/// mark that no other item starts with, because the same words can also come from another place to cut them.
fn run(download: &str, between: &str, text: &str) -> Option<String> {
    let plain = RUNS_INPUT.captures(text).filter(|_| is_plain(download));
    let mark = if plain.is_some() { "" } else { MARK };
    let hit = plain.or_else(|| MORE_RUNS.captures(text).filter(|hit| !has_own_script(hit, text)))?;
    // A dash with a quote keeps it, so that it does not pay for a plain one.
    let ends = |c: char| hit.get(2).is_none() && (c.is_whitespace() || ";&|)>#\"'`".contains(c));
    let end = if mark.is_empty() { "" } else { "\n" };
    Some(format!("{mark}{download} {between}{}{end}", hit.get(1)?.as_str().trim_end_matches(ends)))
}

/// The downloads that end in a pipe, those that `DOWNLOAD` finds last. Each has the rest of the line.
fn downloads(line: &str) -> impl Iterator<Item = (&str, &str)> {
    let hits = MORE_DOWNLOAD.find_iter(line).filter(|hit| !is_plain(hit.as_str())).chain(DOWNLOAD.find_iter(line));
    hits.map(|hit| (hit.as_str(), &line[hit.end()..]))
}

/// The downloads that a program gets which `PIPED` does not know. So the text of one never is the text of another item.
fn piped(line: &str) -> impl Iterator<Item = String> {
    let texts = downloads(line).filter_map(|(download, rest)| run(download, "", rest));
    // With a mark a text can be longer than a pattern takes, and `PIPED` never starts at one.
    texts.filter(|text| text.starts_with(MARK) || PIPED.find(text).is_none_or(|known| known.start() > 0))
}

/// The unpinned packages that one line fetches, and whether a manifest names each. One that only a newer pattern finds has
/// the end of a line in it.
fn on_line(line: &str, shell: bool, posix: bool) -> Vec<String> {
    if !FETCHES.is_match(line) {
        return Vec::new();
    }
    let line = &*EXPRESSION.replace_all(line, "$$0");
    if if shell { SAID.is_match(line) } else { !ARGUMENT.is_match(line) } {
        return Vec::new();
    }
    let mut found: Vec<String> = NEWEST.captures_iter(line).map(|hit| hit[1].to_owned()).collect();
    if !shell {
        return found;
    }
    found.extend(BRANCH.captures_iter(line).map(|hit| hit[1].to_owned()));
    found.extend(TAKEN.find_iter(line).map(|hit| hit.as_str().to_owned()));
    found.extend(MORE_TAKEN.find_iter(line).map(|hit| format!("{}\n", hit.as_str())));
    found.extend(PIPED.find_iter(line).map(|hit| hit.as_str().to_owned()));
    found.extend(piped(line));
    if !posix || POWERSHELL.is_match(line) {
        found.extend(INVOKED.find_iter(line).chain(INVOKES.find_iter(line)).map(|hit| format!("{}\n", hit.as_str())));
    }
    for hit in INSTALL.captures_iter(line) {
        let words = &hit[7];
        let npx = hit.get(4).is_some();
        let says_yes = |word| matches!(word, "-y" | "--yes" | "-p" | "--package");
        // Without a yes, npx runs what the lockfile installed.
        if HELD.is_match(words) || (npx && !words.split_whitespace().any(says_yes)) {
            continue;
        }
        let runs = npx || hit.get(2).is_some() || RUNS.is_match(&hit[0]);
        let mut value = false;
        for word in words.split_whitespace().map(|word| word.trim_matches(['"', '\'', '`', ')'])) {
            let option = word.starts_with('-');
            let skip = option || value;
            value = option && WITH_VALUE.is_match(word) && !(npx && word == "-p");
            if skip {
                continue;
            }
            // The tools that come with Python are often brought up to date first.
            let own = matches!(word, "pip" | "setuptools" | "wheel");
            let path = word.starts_with('.') || word.contains('/') && !word.starts_with('@');
            let file = hit.get(1).is_some() && (word.ends_with(".whl") || word.ends_with(".tar.gz"));
            if NAME.is_match(word) && !file && !word.contains("==") && !own && !path {
                found.push(word.to_owned());
            } else if ADDRESS.is_match(word) && !word.contains("//localhost") {
                found.push(format!("{word}\n"));
            }
            if runs {
                break;
            }
        }
    }
    found
}

/// Where the lines of a workflow are in its keys.
#[derive(Default)]
struct Block {
    /// The keys above the line, each with its column.
    keys: Vec<(usize, String)>,
    /// Whether the last key has a text of several lines, and whether that is the text of a release.
    text: Option<bool>,
    /// Whether a line before was not plain. What follows it can be in a text that only looks like keys.
    is_lost: bool,
}

impl Block {
    /// Whether the line is in the text of a release.
    fn is_notes(&mut self, line: &str) -> bool {
        let column = line.len() - line.trim_start().len();
        let is_empty = column == line.len();
        if self.is_lost || is_empty || (self.text.is_some() && self.keys.last().is_some_and(|key| column > key.0)) {
            return !self.is_lost && self.text == Some(true);
        }
        self.text = None;
        if line.trim_start().starts_with('#') {
            return false;
        }
        let Some(hit) = PLAIN.captures(line) else {
            self.is_lost = true;
            return false;
        };
        if let Some(key) = hit.get(1) {
            self.keys.retain(|above| above.0 < key.start());
            let above: Vec<_> = self.keys.iter().map(|above| above.1.as_str()).collect();
            let above = matches!(above[..], ["jobs", _, "steps", "with"] | ["runs", "steps", "with"]);
            let name = key.as_str().trim_matches(['"', '\'']);
            self.text = hit.get(2).map(|_| above && name == "body");
            self.keys.push((key.start(), name.to_owned()));
        }
        false
    }
}

/// The unpinned packages in the text that YAML and GitHub make of a line, without those that `known` has.
fn in_text(line: &str, known: &[String]) -> Vec<String> {
    if known.len() > MANY {
        // To read it again would take as long. So each edit of the line is another item.
        return vec![format!("many commands in a line {}\n", digest(line))];
    }
    let value = VALUE.captures(line).and_then(|hit| hit.get(1)).map_or("", |start| start.as_str());
    let mut text = LITERAL.replace_all(line, "$1");
    if value.is_empty() && text == line {
        return Vec::new();
    }
    text = EXPRESSION.replace_all(&text, "$$0").into_owned().into();
    if !value.is_empty() {
        // Elsewhere an escape belongs to the program that gets it, which often only prints it.
        text = unescaped(&text).replace("\\t", " ").replace("\\\"", "\"").into();
    }
    if matches!(value, "{" | "[") {
        text = text.replace(", ", " ").replace('}', " ").into();
    }
    if !FETCHES.is_match(&text) {
        return Vec::new();
    }
    let lines = text.split(if value.is_empty() { "\n" } else { "\\n" });
    let known: Vec<String> = known.iter().map(|package| package.replace("\\\"", "\"")).collect();
    let found = lines.flat_map(|line| on_line(line, true, false)).filter(|package| !known.contains(package));
    found.map(|package| format!("{package} in a text\n")).collect()
}

/// The commands that YAML and GitHub make of a line that holds them in quotes, each in a line.
fn in_yaml(line: &str) -> Cow<'_, str> {
    let line = LITERAL.replace_all(line, "$1");
    let Some(hit) = QUOTED.captures(&line) else { return line };
    let text = match (hit.get(1), hit.get(2)) {
        (Some(text), _) => unescaped(text.as_str()).replace("\\n", "\n").replace("\\\"", "\"").replace("\\t", " "),
        (_, text) => text.map_or("", |text| text.as_str()).replace("''", "'"),
    };
    Cow::Owned(text)
}

/// Each line that fetches an unpinned package: the number, from 1, and the package. A command that is too long goes to `long`.
pub(crate) fn find(file: &Tracked, long: &mut Vec<(usize, u64)>) -> Vec<(usize, String)> {
    // Elsewhere YAML is the settings of some program, and a text in it is no command.
    let yaml = matches!(file.suffix.as_str(), ".yml" | ".yaml");
    if !matches!(file.kind, Kind::Code | Kind::Config) || (yaml && !file.name.starts_with(GITHUB)) {
        return Vec::new();
    }
    let shell = matches!(file.suffix.as_str(), ".sh" | ".bash" | ".yml" | ".yaml" | "" | ".json");
    let posix = matches!(file.suffix.as_str(), ".sh" | ".bash");
    let (mut found, mut in_texts) = (Vec::new(), Vec::new());
    let (mut start, mut joined) = (0, String::new());
    // The same text, where a backslash in a comment joins nothing.
    let mut apart = String::new();
    let mut texts = Texts { unsure: !shell || file.suffix == ".json", ..Texts::default() };
    // The same for the items that version 2.5.0 does not have.
    let mut said = Texts { unsure: texts.unsure, wide: true, ..Texts::default() };
    // A download that ends in a pipe, and its line.
    let mut open: Option<(usize, String)> = None;
    let (mut files, mut block, mut is_text) = (words::Files::new(), Block::default(), false);
    let lines = file.lines.iter().enumerate();
    let lines = lines.flat_map(|(number, line)| line.split(LINE_ENDS).map(move |line| (number, line)));
    // The empty line ends a command that would go on after the last one.
    for (number, line) in lines.chain([(file.lines.len(), "")]) {
        // Such a command has its own text, so that it does not pay for a plain one.
        let end = if number == file.lines.len() { " \\" } else { "" };
        let is_odd = file.lines.get(number).is_none_or(|line| line.contains(LINE_ENDS));
        block.is_lost = block.is_lost || is_odd;
        // A command can go on from a line before into a text.
        let is_said = said.holds(number, line);
        is_text = (yaml && block.is_notes(line) || is_said) && (is_text || joined.is_empty());
        if joined.is_empty() {
            start = number;
            apart.clear();
            if texts.holds(number, line) {
                continue;
            }
        }
        if is_comment(line.trim_start()) {
            continue;
        }
        // A shell command goes on after a backslash.
        if let Some(part) = line.strip_suffix('\\').filter(|_| shell) {
            joined += part;
            apart += part;
            apart += if NOTE.is_match(part) { "\n" } else { "" };
            continue;
        }
        joined += line;
        apart += line;
        if joined.len() >= LIMIT {
            if end.is_empty() {
                long.push((start, hash(&joined)));
            } else {
                found.push((start + 1, too_long(&joined)));
            }
            texts.unsure = true;
            joined.clear();
            continue;
        }
        // Another reader can end a line where the shell does not.
        texts.unsure = texts.unsure || file.lines.get(number).is_some_and(|line| line.contains(LINE_ENDS));
        said.unsure = said.unsure || is_odd;
        if !is_text {
            said.without(&joined, yaml);
        }
        let read = if texts.unsure { &joined } else { texts.without(&joined, yaml) };
        // A backslash in a comment joins nothing, so a joined line is read as a whole.
        let shown = if texts.unsure || start < number { None } else { SHOWN.captures(read) };
        let read = shown.and_then(|hit| hit.get(1)).map_or(read, |command| command.as_str());
        let (known, mut texts_here) = (on_line(read, shell, posix), Vec::new());
        if yaml && in_texts.len() <= MANY && read.contains(['\\', '{']) {
            texts_here = in_text(read, &known);
            in_texts.extend(texts_here.iter().map(|package| (start + 1, format!("{package}{end}"))));
        }
        let idle = file.name.contains("ISSUE_") || files.is_empty() && !read.contains("curl") && !read.contains("wget");
        if shell && !idle && !is_text && (number == file.lines.len() || !read.is_empty()) {
            let read = if yaml { in_yaml(read) } else { read.into() };
            texts_here.extend_from_slice(&known);
            let apart = Some(apart.as_str()).filter(|text| text.contains('\n'));
            let mut here: Vec<(usize, String)> = Vec::new();
            for text in [Some(&*read), apart].into_iter().flatten() {
                let count = here.len();
                // The line ends of the second text can make it longer than a pattern takes.
                for line in text.split('\n') {
                    let line = EXPRESSION.replace_all(line, "$$0");
                    let more = words::read(&mut files, start + 1, &line, &texts_here);
                    let more: Vec<_> = more.into_iter().filter(|item| !here[..count].contains(item)).collect();
                    here.extend(more);
                }
            }
            found.extend(here);
        }
        found.extend(known.into_iter().map(|package| (start + 1, package + end)));
        if shell && !read.trim().is_empty() {
            // No older item has this mark behind a pipe, so this one pays for none.
            found.extend(open.take().and_then(|(line, download)| Some((line, run(&download, "[next line] ", read)?))));
            let last = downloads(read).filter(|(_, rest)| rest.trim().is_empty()).last();
            open = last.filter(|_| !SAID.is_match(read)).map(|(download, _)| (start + 1, download.to_owned()));
        }
        joined.clear();
    }
    // A text without an end can hold commands.
    let mut command = String::new();
    for (number, line) in said.held.into_iter().chain([(file.lines.len(), String::new())]) {
        command += line.strip_suffix('\\').unwrap_or(&line);
        if line.ends_with('\\') {
            continue;
        }
        // A longer one is an item already.
        if command.len() < LIMIT {
            found.extend(words::read(&mut files, number + 1, &command, &[]));
        }
        command.clear();
    }
    for (number, line) in texts.held {
        found.extend(on_line(&line, shell, posix).into_iter().map(|package| (number + 1, package)));
    }
    if in_texts.len() > MANY {
        // One item for the whole file, so that each edit of it is another one.
        in_texts.truncate(1);
        in_texts[0].1 = format!("many commands in texts {}\n", digest(&file.lines));
    }
    found.extend(in_texts);
    found
}
