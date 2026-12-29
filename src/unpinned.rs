//! Packages that a script or a workflow fetches without a fixed version. No manifest names them, so nobody sees an
//! update, and the next run can fetch other code.

use crate::{GITHUB, Kind, Tracked, hash, is_comment, more::LINE_ENDS, piece::LIMIT, quotes::code};

// A name with the tag of the newest version. In a program it is an argument in quotes, or a part of a command.
pattern!(NEWEST, r#"(?:^|[\s"'`=])((?:@[\w.-]+/)?\w[\w./-]*@latest)(?:$|[\s"'`,;)\]])"#);
pattern!(ARGUMENT, r#"(?:^|[^"'`])["'`](?:@[\w.-]+/)?\w[\w./-]*@latest["'`]|["'`](?:npx|bunx|npm|pnpm|yarn|go|uvx)\s"#);
pattern!(EXPRESSION, r"\$\{\{.*?\}\}");
pattern!(BRANCH, r"(?:\bgo\s+(?:install|run|get)\s.*?|^\s*(?:-\s*)?uses:\s*)([\w][\w./-]*@(?:main|master|HEAD))\b");
pattern!(PIPED, r"\b(?:curl|wget)\s[^|;&]*\|\s*(?:sudo\s+(?:-\w+\s+)*)?(?:/bin/|env\s+)?(?:ba|z|da)?sh\b");
// The same, where the shell takes the download as its script.
pattern!(
    TAKEN,
    r#"(?:\b(?:(?:ba|z|da)?sh|source)|(?:^|[\s;&|])\.)\s+(?:-\w+\s+)*<\(\s*(?:curl|wget)\s[^)]*\)|\b(?:(?:ba|z|da)?sh\s+(?:-\w+\s+)*?-\w*c|eval)\s+["']?(?:\$\(|`)\s*(?:curl|wget)\s[^)`]*[)`]"#
);
pattern!(
    INSTALL,
    r"\b(?:(pip3?|pipx|uv\s+pip|uv\s+tool)\s+(?:install|run)|(uvx)|(npm)\s+(?:install|i|add)\s+(?:[^\s|;&#>]+\s+)*?(?:-g|--global)|(npx|bunx|pnpm\s+dlx|yarn\s+dlx|npm\s+exec)|(cargo)\s+install|(gem)\s+install)\s+([^|;&#>]*)"
);
pattern!(RUNS, r"^(?:pipx|uv\s+tool)\s+run\s");
pattern!(NAME, r"^@?[A-Za-z][\w./-]*(?:\[[\w,-]+\])?(?:[<>~!]=?[\w.,<>=*]*)?$");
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

// A text that a variable gets. The shell runs no command in it.
pattern!(
    TEXT,
    r#"^\s*(?:(?:export|local|readonly|declare)\s+(?:-\w+\s+)*)?[A-Za-z_]\w*\+?=(?:"(?:[^"\\`$]|\\.|\$[^("])*\$?"|'[^']*')"#
);
// A comment, or a text that is only shown, at the end of a line. Before it nothing starts a text that could hold it.
pattern!(SHOWN, r#"^([^"'`\\{]*?)(?:(?:;|&&|\|\|)\s*echo\s+(?:"[^"`$\\]*"|'[^']*')\s*|\s#.*)$"#);
pattern!(HERE, r#"<<-?\s*(?:(\w+)|"(\w+)"|'(\w+)')"#);
// These only write what they read, and nothing else in the line may run it.
pattern!(WRITES, r"(?:^|[\s(])(?:cat|tee)\s[^;&|]*<<");
pattern!(READER, r"\|\s*(?:tee|cat|sed|grep)\s");
pattern!(
    MAY_RUN,
    r"(?:\b|_)(?:ba|z|da|k|s)?sh\b|\b(?:eval|source|exec|xargs|su|at|python\d*|node|perl|ruby)\b|#|<\(|>\(|\(\(|<<<"
);

/// Follows a shell script over its lines, to leave out the texts in it.
#[derive(Default)]
struct Texts {
    /// The word that ends the here-document, whether the shell looks for commands in it, and the column of its first line.
    here: Option<(String, bool, usize)>,
    /// What stood in it. Without an end it is no text.
    held: Vec<(usize, String)>,
    /// Whether some line before could start a text that this does not follow.
    unsure: bool,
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
        let left = !text.is_empty() && line.len() - line.trim_start().len() < *column;
        if left || (*open && (text.contains("$(") || text.contains('`'))) {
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
            && let [op] = &HERE.captures_iter(line).collect::<Vec<_>>()[..]
            && bare.matches("<<").count() == 1
            && WRITES.is_match(&bare)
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

/// The unpinned packages that one line fetches, and whether a manifest names each.
fn on_line(line: &str, shell: bool) -> Vec<String> {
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
    found.extend(PIPED.find_iter(line).map(|hit| hit.as_str().to_owned()));
    for hit in INSTALL.captures_iter(line) {
        let words = &hit[7];
        if HELD.is_match(words) {
            continue;
        }
        let npx = hit.get(4).is_some();
        // Without a yes, npx runs what the lockfile installed.
        if npx && !words.split_whitespace().any(|word| matches!(word, "-y" | "--yes" | "-p" | "--package")) {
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
            }
            if runs {
                break;
            }
        }
    }
    found
}

/// Each line that fetches an unpinned package: the number, from 1, and the package. A command that is too long goes to `long`.
pub(crate) fn find(file: &Tracked, long: &mut Vec<(usize, u64)>) -> Vec<(usize, String)> {
    if !matches!(file.kind, Kind::Code | Kind::Config) {
        return Vec::new();
    }
    // Elsewhere YAML is the settings of some program, and a text in it is no command.
    let yaml = matches!(file.suffix.as_str(), ".yml" | ".yaml");
    if yaml && !file.name.starts_with(GITHUB) {
        return Vec::new();
    }
    let shell = matches!(file.suffix.as_str(), ".sh" | ".bash" | ".yml" | ".yaml" | "" | ".json");
    let mut found = Vec::new();
    let (mut start, mut joined) = (0, String::new());
    let mut texts = Texts { unsure: !shell || file.suffix == ".json", ..Texts::default() };
    let lines = file.lines.iter().enumerate();
    for (number, line) in lines.flat_map(|(number, line)| line.split(LINE_ENDS).map(move |line| (number, line))) {
        if joined.is_empty() {
            start = number;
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
            continue;
        }
        joined += line;
        if joined.len() >= LIMIT {
            long.push((start, hash(&joined)));
            texts.unsure = true;
            joined.clear();
            continue;
        }
        // Another reader can end a line where the shell does not.
        texts.unsure = texts.unsure || file.lines[number].contains(LINE_ENDS);
        let read = if texts.unsure { &joined } else { texts.without(&joined, yaml) };
        // A backslash in a comment joins nothing, so a joined line is read as a whole.
        let shown = if texts.unsure || start < number { None } else { SHOWN.captures(read) };
        let read = shown.and_then(|hit| hit.get(1)).map_or(read, |command| command.as_str());
        found.extend(on_line(read, shell).into_iter().map(|package| (start + 1, package)));
        joined.clear();
    }
    for (number, line) in texts.held {
        found.extend(on_line(&line, shell).into_iter().map(|package| (number + 1, package)));
    }
    found
}
