//! slopgate: measure slop in a git checkout and refuse a change that adds more.
//!
//! Every gated metric is a list of items, and lower is better. A pull request
//! is compared with its base, so a repository needs no stored budget: each
//! merge becomes the next baseline.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::process::Command;

/// Declares a pattern that is compiled on its first use.
macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).expect("the pattern is valid"));
    };
}

pub mod analysers;
pub mod gate;
pub mod manifest;

pub use analysers::Tools;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The metrics that may not grow, in the order of the report.
pub const GATED: [&str; 9] = [
    "security_suppressions",
    "suppressions",
    "lint_config",
    "todo_markers",
    "dependencies",
    "duplicate_lines",
    "orphan_definitions",
    "unmeasured_files",
    "gate_workflow",
];
/// A block of this many identical lines in two places is a duplicate.
pub const WINDOW: usize = 6;
/// A block whose lines differ only in names and literals is a duplicate when it has this much structure.
const SHAPE_TOKENS: usize = 24;
const SHAPE_DISTINCT_LINES: usize = 5;
const MAX_FILE_BYTES: u64 = 1 << 20;

const SOURCE: [&str; 11] = [".go", ".py", ".sh", ".bash", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".rs"];
const CONFIG: [&str; 17] = [
    ".yml", ".yaml", ".service", ".timer", ".toml", ".json", ".jsonc", ".html", ".css", ".in", ".example", ".mod",
    ".txt", ".cfg", ".ini", ".conf", "",
];
const SECTIONED_LINT_FILES: [&str; 4] = ["pyproject.toml", "setup.cfg", "tox.ini", "Cargo.toml"];
/// Words that keep their meaning when a line is reduced to its shape.
const KEYWORDS: [&str; 44] = [
    "if", "else", "elif", "for", "while", "return", "def", "func", "fn", "function", "class", "struct", "let", "var",
    "const", "match", "case", "switch", "break", "continue", "try", "except", "catch", "finally", "raise", "throw",
    "in", "not", "and", "or", "async", "await", "defer", "go", "range", "type", "impl", "then", "fi", "do", "done",
    "esac", "yield", "with",
];

re!(
    SKIP,
    r"(^|/)(vendor|node_modules|third_party|dist|target)/|\.min\.(js|css)$|(^|/)(go\.sum|package-lock\.json|[^/]*\.lock)$"
);
/// GitHub runs what is in here, so no name in it is a test path or is skipped.
const GITHUB: &str = ".github/";
// A name with a control character could forge a workflow command in the log.
re!(CONTROL, r"[\x00-\x1f\x7f]");
re!(
    TEST,
    r"(^|/)(tests?|testdata|testutil|fixtures|mocks|__tests__)/|(^|/)(test[_-][^/]*|conftest\.py|noxfile\.py)$|[_.-](test|spec)\.[a-z]+$"
);
re!(
    SECURITY_SUPPRESSION,
    r"(?i)#\s*nosec|nosemgrep|zizmor:\s*ignore|NOSONAR|nolint:[\w,]*gosec|gitleaks:allow|trivy:ignore|checkov:skip|tfsec:ignore|noqa:[\w, ]*\bS\d{3}"
);
re!(
    SUPPRESSION,
    r"(?i)shellcheck\s+disable=|//\s*nolint|#\s*(\w+:\s*)?noqa|type:\s*ignore|pylint:\s*disable|eslint-disable|@ts-(ignore|expect-error|nocheck)|pragma:\s*no cover|//\s*lint:(file-)?ignore|pyright:\s*ignore|pyre-ignore|biome-ignore|istanbul\s+ignore|#\s*fmt:\s*off|#!?\[(allow|expect)\("
);
re!(TODO, r"\b(TODO|FIXME|XXX|HACK)\b");
re!(
    DEFINITION,
    r"^\s*(?:func\s+(?:\([^)]*\)\s*)?|(?:async\s+)?def\s+|class\s+|(?:export\s+)?(?:async\s+)?function\s+|(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*fn\s+)([A-Za-z_]\w*)|^([A-Za-z_]\w*)\s*\(\)\s*\{"
);
// Names that a runtime, a framework or a test runner calls, so no caller is in the repository.
re!(
    CALLED_BY_RUNTIME,
    r"^(main|init|__\w+__|(Test|Benchmark|Example|Fuzz)\w*|test_\w*|setUp\w*|tearDown\w*|do_[A-Z]+|String|Error|Unwrap|Is|As|Len|Less|Swap|Read|Write|Close|ServeHTTP|(Unm|M)arshal(JSON|Text)|fmt|from|try_from|from_str|default|drop|next|eq|cmp|partial_cmp|hash|deref)$"
);
// Lines that carry no logic of their own: comments, imports, lone strings and lone brackets.
re!(NOT_LOGIC, r#"^(#|//|/\*|\*|import\b|from\b|package\b|use\b|"[^"]*",?$|'[^']*',?$|[^A-Za-z0-9]*$)"#);
re!(WORD, r"[A-Za-z_]\w*");
re!(TOKEN, r#"[A-Za-z_]\w*|\d[\w.]*|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|\S"#);
re!(
    LINT_FILE,
    r"^\.?(shellcheckrc|golangci\.(ya?ml|toml|json)|ruff\.toml|flake8|pylintrc|mypy\.ini|pyrightconfig\.json|bandit(\.ya?ml)?|eslintrc(\.[a-z]+)?|eslintignore|eslint\.config\.[cm]?[jt]s|biome\.jsonc?|zizmor\.ya?ml|semgrepignore|gitleaksignore|gitleaks\.toml|trivyignore|hadolint\.ya?ml|yamllint(\.ya?ml)?|markdownlint(\.[a-z0-9-]+)?|markdownlintignore|clippy\.toml|staticcheck\.conf|actionlint\.ya?ml|codespellrc|stylelintrc(\.[a-z]+)?|osv-scanner\.toml)$"
);
re!(
    LINT_SECTION,
    r"^\[+\s*((tool[.:])?(ruff|mypy|pylint|pyright|bandit|flake8|pycodestyle|pydocstyle|coverage|vulture)\b|(workspace\.)?lints\b)"
);
// The same sections as dotted keys, and as keys of the `tool` table.
re!(LINT_KEY, r"^(tool\.(ruff|mypy|pylint|pyright|bandit|coverage|vulture)[.=]|tool=|(workspace\.)?lints[.=])");
re!(TOOL_KEY, r"^(ruff|mypy|pylint|pyright|bandit|coverage|vulture)[.=]");
// Only a full commit with a plain version comment, and only a known label of an Ubuntu runner. Anything else stays in the shape.
re!(PIN, r"^(\s*-?\s*uses:\s*[^@\s]+)@[0-9a-f]{40} +# *v?[0-9][0-9A-Za-z.+-]*$");
re!(RUNNER, r"^(\s*runs-on:) +ubuntu-(?:latest|2[46]\.04(?:-arm)?)$");
/// The gate can hold its pins in this composite action, so each file in it belongs to the gate.
const GATE_ACTION: &str = ".github/actions/slopgate/";

/// A control character in the text could forge a workflow command in the log, so each one becomes a space.
fn printable(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// One thing that a metric counts. Two items are the same thing when their keys are equal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Item {
    pub key: String,
    pub file: String,
    /// The line in the file, from 1; 0 when the item has no single line.
    pub line: usize,
}

impl Item {
    fn at(file: &str, line: usize, text: &str) -> Self {
        Self { key: format!("{}: {}", printable(file), printable(text)), file: file.to_owned(), line }
    }
}

/// What `measure` found in one checkout.
#[derive(Debug, Default)]
pub struct Measured {
    /// Each gated metric and its items, sorted.
    pub items: BTreeMap<&'static str, Vec<Item>>,
    /// Lines of logic outside tests. It is reported and never gated.
    pub logic_lines: usize,
    /// The analysers that were asked for and could not run.
    pub failed_tools: Vec<&'static str>,
}

impl Measured {
    /// The items of one metric.
    #[must_use]
    pub fn of(&self, metric: &str) -> &[Item] {
        self.items.get(metric).map_or(&[], Vec::as_slice)
    }

    /// The keys of the items of one metric.
    #[must_use]
    pub fn keys(&self, metric: &str) -> Vec<&str> {
        self.of(metric).iter().map(|item| item.key.as_str()).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The committed text of a file that git changes on checkout. The checked-out text is listed too.
    Committed,
    Test,
    Code,
    Config,
}

pub(crate) struct Tracked {
    pub name: String,
    pub suffix: String,
    pub kind: Kind,
    pub lines: Vec<String>,
}

struct Logic<'a> {
    number: usize,
    text: &'a str,
    shape: String,
    tokens: usize,
}

/// The tracked files with an attribute that lets git change more than the line ends on checkout.
fn converted(root: &Path, names: &[&str]) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for names in names.chunks(500) {
        let args = [&["check-attr", "--cached", "-z", "working-tree-encoding", "ident", "--"], names].concat();
        let out = git(root, &args)?;
        let fields: Vec<&str> = out.split('\0').collect();
        let set = fields.as_chunks::<3>().0.iter().filter(|field| !["unspecified", "unset"].contains(&field[2]));
        found.extend(set.map(|field| field[0].to_owned()));
    }
    Ok(found)
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&git_bytes(dir, args)?).into_owned())
}

fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()).into());
    }
    Ok(out.stdout)
}

/// The lines without the mark that some editors put before the first.
fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').lines().map(str::to_owned).collect()
}

/// Each tracked text file worth reading, and the names of the files that should be read and cannot be.
fn tracked(root: &Path) -> Result<(Vec<Tracked>, Vec<String>)> {
    let (mut files, mut unmeasured) = (Vec::new(), Vec::new());
    let listed = git_bytes(root, &["ls-files", "-z"])?;
    let raw: Vec<&[u8]> = listed.split(|byte| *byte == 0).filter(|name| !name.is_empty()).collect();
    let names: Vec<String> = raw.iter().map(|name| String::from_utf8_lossy(name).into_owned()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let converted = converted(root, &names)?;
    for (name, raw) in names.into_iter().zip(raw) {
        let github = name.starts_with(GITHUB);
        if !github && SKIP.is_match(name) {
            continue;
        }
        let path = root.join(name);
        // A name that is not UTF-8 was changed when it was read, so its file is not found.
        let odd = CONTROL.is_match(name) || std::str::from_utf8(raw).is_err();
        let meta = path.symlink_metadata();
        if !odd && !meta.as_ref().is_ok_and(std::fs::Metadata::is_file) {
            continue;
        }
        let mut suffix =
            path.extension().map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy().to_lowercase()));
        let test = !github && TEST.is_match(name);
        if !test && !SOURCE.contains(&suffix.as_str()) && !CONFIG.contains(&suffix.as_str()) {
            continue;
        }
        // A file that is not read could hide anything, so it is counted and never skipped in silence.
        let small = meta.is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
        let Some(bytes) = (!odd && small).then(|| std::fs::read(&path).ok()).flatten() else {
            unmeasured.push(name.to_owned());
            continue;
        };
        // GitHub runs the committed text and a checkout holds the other, so both are read.
        if converted.contains(name) {
            let committed = git_bytes(root, &["cat-file", "blob", &format!(":0:{name}")])?;
            if committed != bytes {
                let (name, suffix) = (name.to_owned(), suffix.clone());
                files.push(Tracked { name, suffix, kind: Kind::Committed, lines: lines(&committed) });
            }
        }
        let lines = lines(&bytes);
        if suffix.is_empty() && lines.first().is_some_and(|line| line.starts_with("#!")) {
            ".sh".clone_into(&mut suffix);
        }
        let kind = if test {
            Kind::Test
        } else if SOURCE.contains(&suffix.as_str()) {
            Kind::Code
        } else {
            Kind::Config
        };
        files.push(Tracked { name: name.to_owned(), suffix, kind, lines });
    }
    Ok((files, unmeasured))
}

fn is_comment(text: &str) -> bool {
    let attribute = text.starts_with("#[") || text.starts_with("#!");
    text.starts_with("//") || text.starts_with("/*") || text.starts_with('*') || (text.starts_with('#') && !attribute)
}

/// The numbers, from 0, of the lines that configure a linter.
fn lint_config(name: &str, lines: &[String]) -> Vec<usize> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let whole = LINT_FILE.is_match(base);
    if !whole && !SECTIONED_LINT_FILES.contains(&base) {
        return Vec::new();
    }
    let (mut inside, mut tool) = (whole, false);
    let mut found = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        let text = line.trim();
        // TOML allows quotes and blanks in a key.
        let bare = text.replace(['"', '\'', ' ', '\t'], "");
        if !whole && text.starts_with('[') {
            // A blank can end the name of the linter, so the line is also read as it is.
            inside = LINT_SECTION.is_match(&bare) || LINT_SECTION.is_match(text);
            tool = bare.starts_with("[tool]");
        }
        let key = !whole && (LINT_KEY.is_match(&bare) || (tool && TOOL_KEY.is_match(&bare)));
        if (inside || key) && !text.is_empty() && !text.starts_with(['#', ';']) && !text.starts_with("//") {
            found.push(number);
        }
    }
    found
}

/// A workflow without what a version bump or a move to another runner changes.
/// The first character of each line tells a line that lost its version from a line that never had one.
#[must_use]
pub fn workflow_shape(lines: &[String]) -> String {
    let shaped = lines.iter().map(|line| {
        let kept = PIN.captures(line).or_else(|| RUNNER.captures(line));
        kept.map_or_else(|| format!("={line}"), |kept| format!("~{}", &kept[1]))
    });
    shaped.collect::<Vec<_>>().join("\n")
}

/// A line with each name and each literal replaced, so that a renamed copy has the same shape.
fn shape(text: &str) -> (String, usize) {
    let tokens: Vec<&str> = TOKEN
        .find_iter(text)
        .map(|token| match token.as_str() {
            word if KEYWORDS.contains(&word) => word,
            word if word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => "$",
            word if word.starts_with(|c: char| c.is_ascii_digit()) => "0",
            word if word.starts_with(['"', '\'']) => "s",
            other => other,
        })
        .collect();
    (tokens.join(" "), tokens.len())
}

/// The (file, line of logic) pairs that sit in a block that occurs in two places.
fn copies<'a, K: Hash + Eq>(
    logic: &'a [(&str, Vec<Logic>)],
    key: impl Fn(&'a Logic) -> K,
    counts: impl Fn(&[Logic]) -> bool,
) -> BTreeSet<(usize, usize)> {
    let mut seen: HashMap<Vec<K>, Vec<(usize, usize)>> = HashMap::new();
    for (file, (_, rows)) in logic.iter().enumerate() {
        for (start, block) in rows.windows(WINDOW).enumerate().filter(|(_, block)| counts(block)) {
            seen.entry(block.iter().map(&key).collect()).or_default().push((file, start));
        }
    }
    let mut duplicated = BTreeSet::new();
    for places in seen.values() {
        let several_files = places.iter().any(|(file, _)| *file != places[0].0);
        let first = places.iter().map(|(_, start)| *start).min().unwrap_or_default();
        let last = places.iter().map(|(_, start)| *start).max().unwrap_or_default();
        for &(file, start) in places {
            // The same block in two files counts; in one file only when the copies do not overlap.
            if several_files || start - first >= WINDOW || last - start >= WINDOW {
                duplicated.extend((0..WINDOW).map(|offset| (file, start + offset)));
            }
        }
    }
    duplicated
}

fn has_structure(block: &[Logic]) -> bool {
    let distinct: BTreeSet<&str> = block.iter().map(|row| row.shape.as_str()).collect();
    distinct.len() >= SHAPE_DISTINCT_LINES && block.iter().map(|row| row.tokens).sum::<usize>() >= SHAPE_TOKENS
}

/// Measure the checkout at `root`. An analyser in `tools` replaces the name matching for its language.
///
/// # Errors
/// When git cannot list the files of `root`.
pub fn measure(root: &Path, tools: &Tools) -> Result<Measured> {
    let (files, unmeasured) = tracked(root)?;
    let mut measured = Measured::default();
    let mut add = |metric: &'static str, item: Item| measured.items.entry(metric).or_default().push(item);
    for name in &unmeasured {
        add("unmeasured_files", Item::at(name, 0, "cannot be read"));
    }
    let mut deps: BTreeMap<String, &str> = BTreeMap::new();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    let mut logic: Vec<(&str, Vec<Logic>)> = Vec::new();
    let mut defined: Vec<(&str, &Tracked, usize)> = Vec::new();

    for file in &files {
        // YAML ends a line at a lone carriage return too.
        let lines: Vec<String> = file.lines.iter().flat_map(|line| line.split('\r')).map(str::to_owned).collect();
        if file.kind != Kind::Test {
            // Go reads a lone carriage return as a blank and YAML reads it as a line end, so both readings count.
            let whole = manifest::dependencies(&file.name, &file.lines);
            for dep in manifest::dependencies(&file.name, &lines).into_iter().chain(whole) {
                // An action is one dependency however many workflows use it.
                // A package counts once for each manifest that names it.
                let key = if dep.starts_with("action:") { dep } else { format!("{}: {dep}", file.name) };
                deps.entry(key).or_insert(&file.name);
            }
        }
        for number in lint_config(&file.name, &lines) {
            add("lint_config", Item::at(&file.name, number + 1, lines[number].trim()));
        }
        let gate_place = file.name.starts_with(".github/workflows/") || file.name.starts_with(".github/actions/");
        let named = || file.lines.iter().any(|line| line.contains("slopgate"));
        if file.name.starts_with(GATE_ACTION) || (gate_place && named()) {
            let mut hasher = DefaultHasher::new();
            workflow_shape(&file.lines).hash(&mut hasher);
            add("gate_workflow", Item::at(&file.name, 0, &format!("workflow {:016x}", hasher.finish())));
        }
        for (number, line) in file.lines.iter().enumerate() {
            if SECURITY_SUPPRESSION.is_match(line) {
                add("security_suppressions", Item::at(&file.name, number + 1, line.trim()));
            } else if SUPPRESSION.is_match(line) {
                add("suppressions", Item::at(&file.name, number + 1, line.trim()));
            }
            if TODO.is_match(line) {
                add("todo_markers", Item::at(&file.name, number + 1, line.trim()));
            }
        }
        if matches!(file.kind, Kind::Test | Kind::Committed) {
            continue;
        }
        for line in file.lines.iter().filter(|line| !is_comment(line.trim_start())) {
            for word in WORD.find_iter(line) {
                *uses.entry(word.as_str()).or_default() += 1;
            }
        }
        if file.kind != Kind::Code {
            continue;
        }
        let rows = file.lines.iter().enumerate().map(|(number, line)| (number, line.trim()));
        let rows = rows.filter(|(_, text)| !text.is_empty() && !NOT_LOGIC.is_match(text));
        let rows: Vec<Logic> = rows
            .map(|(number, text)| {
                let (shape, tokens) = shape(text);
                Logic { number: number + 1, text, shape, tokens }
            })
            .collect();
        measured.logic_lines += rows.len();
        logic.push((&file.name, rows));
        for (number, line) in file.lines.iter().enumerate() {
            // A framework registers a decorated definition, so no caller is in the repository.
            let decorated = number > 0 && {
                let before = file.lines[number - 1].trim_start();
                before.starts_with('@') || before.starts_with("#[")
            };
            if let Some(found) = DEFINITION.captures(line)
                && !decorated
                && let Some(symbol) = found.get(1).or(found.get(2))
            {
                defined.push((symbol.as_str(), file, number + 1));
            }
        }
    }

    // A link, or a file that is not read, belongs to the gate too.
    for entry in git(root, &["ls-files", "-s", "-z", "--", GATE_ACTION])?.split_terminator('\0') {
        if let Some((blob, name)) = entry.split_once('\t')
            && !files.iter().any(|file| file.name == name)
        {
            add("gate_workflow", Item::at(name, 0, &format!("file {blob}")));
        }
    }

    for (key, file) in deps {
        add("dependencies", Item { key: printable(&key), file: file.to_owned(), line: 0 });
    }

    let mut analysed: Vec<&str> = Vec::new();
    for (suffix, name, found) in analysers::run(tools, root, &files) {
        match found {
            Some(orphans) => {
                analysed.push(suffix);
                for item in orphans {
                    add("orphan_definitions", item);
                }
            }
            None => measured.failed_tools.push(name),
        }
    }
    for (symbol, file, line) in defined {
        let by_name = !analysed.contains(&file.suffix.as_str());
        if by_name && uses.get(symbol) == Some(&1) && !CALLED_BY_RUNTIME.is_match(symbol) {
            add("orphan_definitions", Item::at(&file.name, line, symbol));
        }
    }

    let mut duplicated = copies(&logic, |row| row.text, |_| true);
    duplicated.extend(copies(&logic, |row| row.shape.as_str(), has_structure));
    for (file, index) in duplicated {
        let (name, rows) = &logic[file];
        add("duplicate_lines", Item::at(name, rows[index].number, rows[index].text));
    }

    measured.items.values_mut().for_each(|found| found.sort());
    Ok(measured)
}
