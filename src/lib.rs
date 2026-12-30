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

/// A pattern of the additions, which takes a line or a piece.
macro_rules! pattern {
    ($name:ident, $pattern:expr) => {
        static $name: std::sync::LazyLock<crate::piece::Pattern> =
            std::sync::LazyLock::new(|| crate::piece::Pattern::new($pattern));
    };
}

pub mod analysers;
mod budget;
mod copies;
pub mod gate;
mod hollow;
mod idle;
pub mod manifest;
mod more;
mod piece;
mod quotes;
mod unpinned;
mod words;

use budget::{Budget, KEPT, WORK};

pub use analysers::Tools;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The metrics that may not grow, in the order of the report.
pub const GATED: [&str; 12] = [
    "security_suppressions",
    "suppressions",
    "lint_config",
    "todo_markers",
    "dependencies",
    "unpinned_packages",
    "duplicate_lines",
    "orphan_definitions",
    "hollow_tests",
    "idle_code",
    "unmeasured_files",
    "gate_workflow",
];
/// A block of this many identical lines in two places is a duplicate.
pub const WINDOW: usize = 6;
/// A block whose lines differ only in names and literals is a duplicate when it has this much structure.
const SHAPE_TOKENS: usize = 24;
const SHAPE_DISTINCT_LINES: usize = 5;
const MAX_FILE_BYTES: u64 = 1 << 20;
/// The work to read a file that version 2.1.0 does not read, with the git process that it can need.
const LATE_FILE: usize = 5_000_000;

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
// Only hashes and dates.
re!(STAMP, r"^(?:%(?:[HhTtPp]|[ac][dtiIs])|[ .,:_-])*$");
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
/// What an item says of a checkout that is too much to read.
const TOO_MUCH: &str = "too much to read";
/// The name that a report gives to a checkout that is too much to read.
const CHECKOUT: &str = "the whole checkout";

/// The gate can hold its pins in this composite action, so each file in it belongs to the gate.
const GATE_ACTION: &str = ".github/actions/slopgate/";

/// The folder of a file, or nothing at the root.
/// Whether an archive holds another text in place of a `$Format:...$`. In a script, a hash or a date is no command.
fn is_rewritten(bytes: &[u8], runs: bool) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let mut formats = text.split("$Format:").skip(1);
    formats.any(|rest| runs || rest.split_once('$').is_none_or(|(format, _)| !STAMP.is_match(format)))
}

fn folder(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Whether GitHub can run the file as a workflow or as a part of an action.
fn can_run(name: &str) -> bool {
    name.starts_with(".github/workflows/") || name.starts_with(".github/actions/")
}

fn hash(of: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// The same for an item that stands for a whole line or file. Nobody finds two of them that share both numbers.
fn digest(of: impl Hash + Copy) -> String {
    format!("{:016x}{:016x}", hash(of), hash((of, 1)))
}

/// A control character in the text could forge a workflow command in the log, so each one becomes a space.
fn printable(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// The end of a dependency that version 2.4.0 finds without it. One that only a newer version finds ends in one end of a line. No other item has one in its key, so the text of none is the same.
pub(crate) const LATER: &str = "\n\n";

/// One thing that a metric counts. Two items are the same thing when their keys are equal and name the same file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Item {
    pub key: String,
    /// What a report shows in place of the key.
    pub shown: Option<String>,
    pub file: String,
    /// The line in the file, from 1; 0 when the item has no single line.
    pub line: usize,
    /// Whether version 2.4.0 finds it too.
    pub is_old: bool,
}

impl Item {
    fn at(file: &str, line: usize, text: &str) -> Self {
        let key = format!("{}: {}", printable(file), printable(text));
        Self { key, shown: None, file: file.to_owned(), line, is_old: true }
    }

    /// The same item in a report, with another text in its key.
    fn keyed(self, text: &str) -> Self {
        Self { key: Self::at(&self.file, 0, text).key, shown: Some(self.key), ..self }
    }

    /// The item of a file that should be read and is not.
    fn unread(file: &str) -> Self {
        Self::at(file, 0, "cannot be read")
    }

    /// The same item with the mark of one that version 2.5.0 does not find, so that it pays for none of that version.
    fn newer(self) -> Self {
        let shown = self.text().to_owned();
        Self { key: self.key + "\n", shown: Some(shown), is_old: false, ..self }
    }

    /// The key and where the name of its file ends in it, so that no name of another file makes the same item.
    fn identity(&self) -> (&str, usize) {
        let file = printable(&self.file);
        (&self.key, if self.key.starts_with(&file) { file.len() } else { 0 })
    }

    /// What a report shows.
    #[must_use]
    pub fn text(&self) -> &str {
        self.shown.as_deref().unwrap_or(&self.key)
    }
}

/// What `measure` found in one checkout.
#[derive(Debug, Default)]
pub struct Measured {
    /// The floor: each gated metric and its items, sorted, as version 2.1.0 finds them.
    pub items: BTreeMap<&'static str, Vec<Item>>,
    /// The items that version 2.1.0 does not find. They are compared alone.
    pub more: BTreeMap<&'static str, Vec<Item>>,
    /// For a file with two texts, committed and checked out, the floor has the marks of both. Here are only the marks of
    /// one text of each file, when some file has two.
    plain: BTreeMap<&'static str, Vec<Item>>,
    /// The actions, each with its commit or tag. One of them is an item only beside the pins of the base.
    pins: Vec<manifest::Pin>,
    /// The folder of the version of slopgate that runs, if a runner says it.
    folder: String,
    /// Whether the budget ended the search, so that `pins` can lack some.
    is_cut: bool,
    /// The copies in the tests behind the additions to `duplicate_lines`.
    copies: Vec<copies::Copy>,
    /// The names of the files that `copies` numbers.
    copied_files: Vec<String>,
    /// How often each line of logic stands in the tests.
    texts: HashMap<u64, usize>,
    /// Lines of logic outside tests. It is reported and never gated.
    pub logic_lines: usize,
    /// The analysers that were asked for and could not run.
    pub failed_tools: Vec<&'static str>,
}

impl Measured {
    /// The items of the floor of one metric.
    #[must_use]
    pub fn of(&self, metric: &str) -> &[Item] {
        self.items.get(metric).map_or(&[], Vec::as_slice)
    }

    /// The items of both lists of one metric. One that a report would show in the same way in both is here once.
    #[must_use]
    pub fn all(&self, metric: &str) -> Vec<&Item> {
        let mut all = both(self.of(metric).iter().collect(), self.more.get(metric).into_iter().flatten());
        all.sort_by_key(|item| (item.text(), item.line));
        all
    }

    /// Give the additions of each renamed file its new name, so that they are compared with those of that file. A link
    /// that moves to another folder points at another file, so it stays.
    pub fn follow(&mut self, renames: &HashMap<String, String>) {
        // The checkout as a whole is no file, also when a file has this name.
        let whole = Item::at(CHECKOUT, 0, TOO_MUCH).key;
        for item in self.more.values_mut().flatten().filter(|item| !item.key.starts_with(&whole)) {
            let Some(name) = renames.get(&item.file) else { continue };
            if let Some(rest) = item.key.strip_prefix(&printable(&item.file))
                && (folder(name) == folder(&item.file) || !rest.contains(more::LINK))
            {
                item.key = format!("{}{rest}", printable(name));
                name.clone_into(&mut item.file);
            }
        }
        self.pins.iter_mut().for_each(|pin| {
            if let Some(name) = renames.get(&*pin.file) {
                pin.file = name.as_str().into();
            }
        });
    }

    /// What a report shows of the items of one metric.
    #[must_use]
    pub fn keys(&self, metric: &str) -> Vec<&str> {
        self.all(metric).into_iter().map(Item::text).collect()
    }
}

/// The items of both lists, without those of `more` that a report would show in the same way as one of the floor.
fn both<'a>(mut floor: Vec<&'a Item>, more: impl IntoIterator<Item = &'a Item>) -> Vec<&'a Item> {
    let shown: BTreeSet<(&str, usize)> = floor.iter().map(|item| (item.text(), item.line)).collect();
    floor.extend(more.into_iter().filter(|item| !shown.contains(&(item.text(), item.line))));
    floor
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The committed text of a file that git changes on checkout. The checked-out text is listed too.
    Committed,
    Test,
    Code,
    Config,
    /// A `go.work`, or a test of an unknown type in `.github/`. Version 2.1.0 does not read it, so it is no part of the floor.
    Late,
}

pub(crate) struct Tracked {
    pub name: String,
    pub suffix: String,
    pub kind: Kind,
    /// Whether the text starts with a byte order mark. The lines are without it.
    pub marked: bool,
    /// The hash of the bytes.
    pub raw: u64,
    pub lines: Vec<String>,
}

impl Tracked {
    fn size(&self) -> usize {
        size_of(&self.lines)
    }
}

/// The bytes of the lines, with one for each end.
fn size_of(lines: &[String]) -> usize {
    lines.iter().map(|line| line.len() + 1).sum()
}

/// The lines, where each character of `ends` ends one too. Nothing when no line has one.
fn split_at(lines: &[String], ends: impl Fn(char) -> bool + Copy) -> Option<Vec<String>> {
    let split = || lines.iter().flat_map(|line| line.split(ends)).map(str::to_owned).collect();
    lines.iter().any(|line| line.contains(ends)).then(split)
}

struct Logic<'a> {
    number: usize,
    text: &'a str,
    shape: String,
    tokens: Vec<&'a str>,
}

/// The tracked files with an attribute that lets git change more than the line ends, on checkout or in an archive.
fn converted(root: &Path, names: &[&str]) -> Result<BTreeSet<(String, String)>> {
    let mut found = BTreeSet::new();
    for names in names.chunks(500) {
        let args =
            [&["check-attr", "--cached", "-z", "working-tree-encoding", "ident", "export-subst", "--"], names].concat();
        let out = git(root, &args)?;
        let fields: Vec<&str> = out.split('\0').collect();
        let set = fields.as_chunks::<3>().0.iter().filter(|field| !["unspecified", "unset"].contains(&field[2]));
        found.extend(set.map(|field| (field[0].to_owned(), field[1].to_owned())));
    }
    Ok(found)
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&git_bytes(dir, args)?).into_owned())
}

fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    // Without the variable the base could hold a file that the checkout of the runner has as a pointer of Git LFS.
    let out = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_LFS_SKIP_SMUDGE", "1").output()?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()).into());
    }
    Ok(out.stdout)
}

/// Whether some editor put a mark before the first line, and the lines without it.
fn lines(bytes: &[u8]) -> (bool, Vec<String>) {
    let text = String::from_utf8_lossy(bytes);
    let bare = text.trim_start_matches('\u{feff}');
    (bare.len() < text.len(), bare.lines().map(str::to_owned).collect())
}

/// Files that are not read, or not as they are, each with the reason.
type Unread = Vec<(String, &'static str)>;

/// Each tracked text file worth reading, the names of the files that should be read and cannot be, and those that
/// version 2.1.0 passes in silence. What that version does not read comes out of `budget`.
fn tracked(root: &Path, budget: &Budget) -> Result<(Vec<Tracked>, Vec<String>, Unread)> {
    let (mut files, mut unmeasured, mut silent) = (Vec::new(), Vec::new(), Vec::new());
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
        // What a link points at may be read by no name.
        let link = !odd && meta.as_ref().is_ok_and(std::fs::Metadata::is_symlink);
        if !odd && !link && !meta.as_ref().is_ok_and(std::fs::Metadata::is_file) {
            continue;
        }
        let mut suffix = suffix_of(name);
        let named = TEST.is_match(name);
        let test = named && !github;
        let known = test || SOURCE.contains(&suffix.as_str()) || CONFIG.contains(&suffix.as_str());
        if !known && !named && !manifest::is_late(name) {
            continue;
        }
        if link {
            silent.push((name.to_owned(), "link"));
            continue;
        }
        // A file that is not read could hide anything, so it is counted and never skipped in silence.
        let small = meta.is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
        if !known && small && budget.work(LATE_FILE).is_none() {
            continue;
        }
        let Some(bytes) = (!odd && small).then(|| std::fs::read(&path).ok()).flatten() else {
            if known {
                unmeasured.push(name.to_owned());
            } else {
                silent.push((name.to_owned(), "in .github"));
            }
            continue;
        };
        _ = budget.work(4 * bytes.len());
        if !known && budget.keep(4 * bytes.len()).is_none() {
            continue;
        }
        let has = |attribute: &str| converted.contains(&(name.to_owned(), attribute.to_owned()));
        // A runner can load an action from the archive, where git replaces each `$Format:...$` by text that is not read.
        let runs = github || manifest::is_manifest(name);
        let shell = matches!(suffix.as_str(), ".sh" | ".bash");
        if has("export-subst") && (runs || shell) && is_rewritten(&bytes, runs) {
            silent.push((name.to_owned(), "archived"));
        }
        // Git LFS holds the text elsewhere. It reads a pointer with any blanks before it.
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        if (runs || manifest::is_late(name) || SOURCE.contains(&suffix.as_str()))
            && start.trim_start().starts_with("version http")
        {
            silent.push((name.to_owned(), "pointer"));
        }
        // GitHub runs the committed text and a checkout holds the other, so both are read.
        if has("working-tree-encoding") || has("ident") {
            let committed = git_bytes(root, &["cat-file", "blob", &format!(":0:{name}")])?;
            if committed != bytes {
                // Only the checked-out text is compared with other code. That is enough when the committed one has no letter.
                let letters = committed.iter().any(u8::is_ascii_alphabetic);
                if letters && has("working-tree-encoding") && SOURCE.contains(&suffix.as_str()) {
                    silent.push((name.to_owned(), "encoded"));
                }
                let kind = if known { Kind::Committed } else { Kind::Late };
                let (name, suffix) = (name.to_owned(), suffix.clone());
                let (raw, (marked, lines)) = (hash(&committed), lines(&committed));
                files.push(Tracked { name, suffix, kind, marked, raw, lines });
            }
        }
        let (marked, lines) = lines(&bytes);
        if suffix.is_empty() && lines.first().is_some_and(|line| line.starts_with("#!")) {
            ".sh".clone_into(&mut suffix);
        }
        let kind = if !known {
            Kind::Late
        } else if test {
            Kind::Test
        } else if SOURCE.contains(&suffix.as_str()) {
            Kind::Code
        } else {
            Kind::Config
        };
        files.push(Tracked { name: name.to_owned(), suffix, kind, marked, raw: hash(&bytes), lines });
    }
    Ok((files, unmeasured, silent))
}

fn suffix_of(name: &str) -> String {
    Path::new(name).extension().map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
}

fn is_code(name: &str) -> bool {
    SOURCE.contains(&suffix_of(name).as_str())
}

fn is_comment(text: &str) -> bool {
    let attribute = text.starts_with("#[") || text.starts_with("#!");
    text.starts_with("//") || text.starts_with("/*") || text.starts_with('*') || (text.starts_with('#') && !attribute)
}

/// The numbers, from 0, of the lines that configure a linter. The floor does not read `escapes` in a key.
fn lint_config(name: &str, lines: &[String], escapes: bool) -> Vec<usize> {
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
        let bare = if escapes { more::unescaped(text) } else { text.into() }.replace(['"', '\'', ' ', '\t'], "");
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
fn shape(tokens: &[&str]) -> String {
    let shaped: Vec<&str> = tokens
        .iter()
        .map(|token| match *token {
            word if KEYWORDS.contains(&word) => word,
            word if word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => "$",
            word if word.starts_with(|c: char| c.is_ascii_digit()) => "0",
            word if word.starts_with(['"', '\'']) => "s",
            other => other,
        })
        .collect();
    shaped.join(" ")
}

/// The lines of logic of a file.
fn logic_of(file: &Tracked) -> Vec<Logic<'_>> {
    let rows = file.lines.iter().enumerate().map(|(number, line)| (number, line.trim()));
    let rows = rows.filter(|(_, text)| !text.is_empty() && !NOT_LOGIC.is_match(text));
    let line = |(number, text)| {
        let tokens = quotes::tokens(text);
        Logic { number: number + 1, text, shape: shape(&tokens), tokens }
    };
    rows.map(line).collect()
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
        // They are in the order of the files and of the lines.
        let (first, last) = (places[0], places[places.len() - 1]);
        for &(file, start) in places {
            // The same block in two files counts; in one file only when the copies do not overlap.
            if first.0 != last.0 || start - first.1 >= WINDOW || last.1 - start >= WINDOW {
                duplicated.extend((0..WINDOW).map(|offset| (file, start + offset)));
            }
        }
    }
    duplicated
}

fn has_structure(block: &[Logic]) -> bool {
    let distinct: BTreeSet<&str> = block.iter().map(|row| row.shape.as_str()).collect();
    distinct.len() >= SHAPE_DISTINCT_LINES && block.iter().map(|row| row.tokens.len()).sum::<usize>() >= SHAPE_TOKENS
}

/// Measure the checkout at `root`. An analyser in `tools` replaces the name matching for its language.
///
/// # Errors
/// When git cannot list the files of `root`.
pub fn measure(root: &Path, tools: &Tools) -> Result<Measured> {
    measure_within(root, tools, WORK, KEPT)
}

/// The same, with another budget for the search beside the floor.
///
/// # Errors
/// When git cannot list the files of `root`.
pub fn measure_within(root: &Path, tools: &Tools, work: usize, kept: usize) -> Result<Measured> {
    let budget = Budget::new(work, kept);
    let (mut files, unmeasured, silent) = tracked(root, &budget)?;
    let mut measured = Measured::default();
    let mut add = |metric: &'static str, item: Item| measured.items.entry(metric).or_default().push(item);
    for name in &unmeasured {
        add("unmeasured_files", Item::unread(name));
    }
    let mut deps: BTreeMap<String, &str> = BTreeMap::new();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    let mut logic: Vec<(&str, Vec<Logic>)> = Vec::new();
    let mut defined: Vec<(&str, &Tracked, usize)> = Vec::new();

    for file in files.iter().filter(|file| file.kind != Kind::Late) {
        // YAML ends a line at a lone carriage return too.
        let split = split_at(&file.lines, |c| c == '\r');
        if file.kind != Kind::Test {
            // Go reads a lone carriage return as a blank and YAML reads it as a line end, so both readings count.
            let readings = [Some(&file.lines), split.as_ref()].into_iter().flatten();
            for dep in readings.flat_map(|lines| manifest::dependencies(&file.name, lines)) {
                // An action is one dependency however many workflows use it.
                // A package counts once for each manifest that names it.
                let key = if dep.starts_with("action:") { dep } else { format!("{}: {dep}", file.name) };
                deps.entry(key).or_insert(&file.name);
            }
        }
        let lines = split.as_ref().unwrap_or(&file.lines);
        for number in lint_config(&file.name, lines, false) {
            add("lint_config", Item::at(&file.name, number + 1, lines[number].trim()));
        }
        let named = || file.lines.iter().any(|line| line.contains("slopgate"));
        if file.name.starts_with(GATE_ACTION) || (can_run(&file.name) && named()) {
            let shape = hash(workflow_shape(&file.lines));
            add("gate_workflow", Item::at(&file.name, 0, &format!("workflow {shape:016x}")));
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
        let rows = logic_of(file);
        measured.logic_lines += rows.len();
        logic.push((&file.name, rows));
        for (number, line) in file.lines.iter().enumerate() {
            // A framework registers a decorated definition, so no caller is in the repository.
            let before = number.checked_sub(1).map_or("", |before| file.lines[before].trim_start());
            let decorated = before.starts_with('@') || before.starts_with("#[");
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
            && !files.iter().any(|file| file.name == name && file.kind != Kind::Late)
        {
            add("gate_workflow", Item::at(name, 0, &format!("file {blob}")));
        }
    }

    for (key, file) in deps {
        add("dependencies", Item { key: printable(&key), shown: None, file: file.to_owned(), line: 0, is_old: true });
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
    // The rest needs the memory.
    drop((logic, uses));
    let entries = git(root, &["ls-files", "-s", "-z"])?;
    let blobs = entries.split_terminator('\0').filter_map(|entry| entry.split_once('\t'));
    // Another commit of a submodule is like another version of a package, unless GitHub runs what is in it.
    // Its address is in `.gitmodules`, of which each edit counts.
    let is_version = |blob: &str, name: &str| blob.starts_with("160000") && !name.starts_with(GITHUB);
    let blobs = blobs.map(|(blob, name)| (name, if is_version(blob, name) { "160000" } else { blob })).collect();
    more::find(&mut files, &silent, &blobs, budget, &mut measured);

    measured.items.values_mut().for_each(|found| found.sort());
    Ok(measured)
}
