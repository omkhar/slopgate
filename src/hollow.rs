//! Tests that prove nothing: one that is switched off, that does nothing, that cannot fail, that repeats another
//! test, or that only reads the text of the source or of the documentation.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{
    Item, Kind, Tracked,
    budget::Budget,
    hash, is_comment,
    piece::{Pattern, pieces, push},
    quotes::{code, literals},
    size_of,
};

pattern!(PY_TEST, r"^(\s*)(?:async\s+)?def\s+(test(?:_\w*|[A-Z0-9]\w*)?)\s*\(");
pattern!(GO_TEST, r"^()func\s+(Test\w*)\s*\(\s*(?:t|_)\s");
pattern!(JS_TEST, r#"^(\s*)(?:test|it)(?:\.\w+)?\(\s*("[^"]*"|'[^']*'|`[^`]*`|.*)"#);
pattern!(RS_TEST, r"^(\s*)(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\(\s*\)");
pattern!(RS_MARK, r"^\s*#\[(\w+::)?test\b");
// Only what is off without a condition: a test that needs another system may say when it runs.
pattern!(
    OFF,
    r"^\s*(?:@(?:unittest\.)?skip\b|@pytest\.mark\.skip\b|#\[ignore\s*\]|x(?:it|test|describe)\(|(?:it|test|describe)\.(?:skip|todo|only)\(|(?:describe|it|test)\(.*\{\s*skip:\s*true)"
);
// Who says why keeps the test in sight. The text of `it.skip` is only its name.
pattern!(
    REASON,
    r#"^\s*(?:@(?:unittest\.)?skip|@pytest\.mark\.skip|(?:self\.|pytest\.|t\.)?[sS]kip(?:Test|f)?)\(\s*(?:reason\s*=\s*|msg\s*=\s*)?["'`][^"'`]*\w{3}"#
);
pattern!(SETUP, r#"^\s*(?:t\.(?:Parallel|Helper)\(\)|"""|''')"#);
pattern!(OFF_FIRST, r"^\s*(?:t\.Skip(?:f|Now)?\(|(?:self\.|pytest\.|t\.)?skip(?:Test)?\((?:[^)]|$))");
pattern!(
    CANNOT_FAIL,
    r"\bassert\s+(?:True|1)\s*(?:$|,|#)|\bassert\s*\(\s*(?:True|true)\s*[,)]|\bassertTrue\(\s*True\s*[,)]|\bassertFalse\(\s*False\s*[,)]|\bassert(?:\.ok)?\(\s*true\s*[,)]|\bassert!\(\s*true\s*[,)]|\bexpect\(true\)\.(?:toBe\(true\)|toBeTruthy\(\)|toEqual\(true\))|\bexpect\(false\)\.toBe\(false\)|\bassert\b.*\bor\s+True\b|\bassert.*\|\|\s*true\b|\bassertGreaterEqual\(\s*len\(.*\),\s*0\s*\)|\bassert\s+len\(.*\)\s*>=\s*0\b"
);
pattern!(
    SAME_SIDES,
    r"\b(?:assert(?:Equal|Is|\.equal|\.strictEqual|\.deepEqual|\.Equal|_eq!)\(|assert\s)\s*(?:t,\s*)?([\w.]+|\x22[^\x22]*\x22)\s*(?:,|==)\s*([\w.]+|\x22[^\x22]*\x22)\s*(?:$|\)|,)"
);
pattern!(CALL, r"([A-Za-z_$][\w$]*!?)\s*\(");
// A test that calls the program checks that it ends without an error, and a fixture can run it for the test.
pattern!(ACTS, r"[\w$>\])!?]\s*[(\[{]|\b(?:assert|raise|throw|await|with)\b|\?");
pattern!(IDENT, r"[A-Za-z_$][\w$]*");
pattern!(PROSE_OR_SOURCE, r"(?i)^.[\w@./${}-]*[\w}-]\.(?:md|rst|adoc|sh|bash|py|js|mjs|cjs|ts|tsx|jsx|go|rs).$");
// A file of settings can only be checked by reading it, so a test that reads one is a check.
pattern!(
    SETTINGS,
    r"(?i)^.[\w@./${}-]*[\w}-]\.(?:ya?ml|json|toml|txt|conf|cfg|ini|env|example|template|service|timer|html|css).$"
);
// The words of a failure and the text about a test do not make another test.
pattern!(MESSAGE, r#"\bt\.(?:Fatal|Error)f?\("(?:[^"\\]|\\.)*"|\A\s*"""[^"]*"""\n?"#);
pattern!(EQUAL, r"[eE]qual\(|\b[a-zA-Z_]\w*\s*[!=]==?\s*[a-zA-Z_]");
pattern!(ROOT, r"(?:\w+\.)?\w*[Rr]oot\(");
pattern!(GO_IMPORT, r#"^(?:import\s+)?\s*(\w+\s+)?"([^"\s]+/([\w.-]+))"$"#);
pattern!(GO_NAME, r"^(?:const|var)\s+(\w+)");
pattern!(
    FUNCTION,
    r"^\s*(?:async\s+)?(?:def|function|func|fn|macro_rules!)\s+(\w+)|^\s*(?:const|let)\s+(\w+)\s*=\s*(?:async\s*)?\(?[\w\s,]*\)?\s*=>"
);
pattern!(
    ASSIGNED,
    r"^\s*(?:const|let|var)?\s*\[?((?:[\w.$]+\s*,\s*)*[\w.$]+)\s*,?\s*\]?(?::\s*[\w<>\[\]]+)?\s*:?=[^=]"
);
pattern!(LOCAL_IMPORT, r#"(?s)^\s*import\b.*from\s+["']\.|require\(\s*["']\."#);
pattern!(PY_IMPORT, r"^\s*(?:from|import)\s+[A-Za-z_]");
pattern!(CATCHES_ALL, r"^\s*except(?:\s+\(?(?:AssertionError|Exception|BaseException)\b.*)?:$");

/// What each byte of a test costs.
const WEIGHT: usize = 45;

/// Calls that read a file, look for words in a text or report a result. A test with another call may run something,
/// and one that takes names out of a text compares two things, which is a check.
const TEXT_CALLS: &str = " test it readFile readFileSync read_text ReadFile open read readdir close Close join Join resolve dirname Dir \
    fileURLToPath Path URL abspath with_name joinpath all match search compile fullmatch escape includes indexOf \
    lastIndexOf startsWith endsWith startswith endswith replace replaceAll split splitlines strip trim trimEnd trimStart \
    slice lower upper toLowerCase toUpperCase count find index rindex filter some every map forEach sort sorted set Set \
    list len String string str range enumerate any byte RegExp Contains ContainsAny Index LastIndex HasPrefix \
    HasSuffix Count Split Cut Fields Replace ReplaceAll TrimSpace ToLower MustCompile MatchString Clean FromSlash ToSlash \
    Errorf Error Fatalf Fatal Helper Run Parallel Log Logf subTest contains lines to_string to_owned unwrap ok equal \
    notEqual strictEqual deepEqual doesNotMatch expect not toBe toMatch toContain toEqual toBeGreaterThan toBeLessThan \
    include_str! ";
const SYNTAX: &str = " if for while switch catch func function return and or not in await async fn match print ";

struct Test<'a> {
    file: &'a Tracked,
    line: usize,
    name: String,
    /// The class or block that holds the test: its first line, from 0, and the line after it.
    holder: (usize, usize),
    /// The lines from the head to the end, without comments.
    body: Vec<&'a str>,
    /// The lines above the head up to an empty one, when the last of them ends a decorator.
    above: Vec<&'a String>,
}

/// The end of the test that starts at `start`: the first line after its body.
fn end(lines: &[String], start: usize, indent: usize, python: bool) -> usize {
    let head = code(&lines[start]);
    if !python && head.matches(['(', '{']).count() == head.matches([')', '}']).count() {
        return start + 1;
    }
    let mut quoted = false;
    for (number, line) in lines.iter().enumerate().skip(start + 1) {
        let was = quoted;
        let marks = if python {
            line.matches("\"\"\"").count() + line.matches("'''").count()
        } else {
            line.matches('`').count()
        };
        quoted ^= marks % 2 == 1;
        if was || line.trim().is_empty() || width(line) > indent {
            continue;
        }
        if python && !line.trim_start().starts_with([')', '#']) {
            return number;
        }
        if line.trim_start().starts_with('}') {
            return number;
        }
    }
    lines.len()
}

fn width(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The class or block around each line, or the whole file.
fn holders(lines: &[String]) -> Vec<(usize, usize)> {
    let (mut ends, mut around) = (vec![lines.len(); lines.len()], vec![None; lines.len()]);
    let mut open: Vec<usize> = Vec::new();
    for (number, line) in lines.iter().enumerate().filter(|(_, line)| !line.trim().is_empty()) {
        while let Some(last) = open.pop_if(|last| width(&lines[*last]) >= width(line)) {
            ends[last] = number;
        }
        around[number] = open.last().copied();
        open.push(number);
    }
    around.into_iter().map(|start| start.map_or((0, lines.len()), |start| (start, ends[start]))).collect()
}

/// How many bytes of one file may still be read. Tests, their holders and helpers can stand in each other, and one that
/// never ends goes on to the end of the file, so without a limit the work could grow with the square of the file.
struct Share<'b> {
    left: usize,
    whole: &'b Budget,
}

impl<'b> Share<'b> {
    fn of(file: &Tracked, whole: &'b Budget) -> Self {
        Self { left: 12 * file.size(), whole }
    }

    fn spend(&mut self, lines: &[String]) -> Option<()> {
        let size = size_of(lines);
        self.left = self.left.checked_sub(size)?;
        self.whole.work(WEIGHT * size)
    }
}

/// The tests of a file, or nothing when they would take too long to read.
fn tests<'a>(file: &'a Tracked, budget: &mut Share) -> Option<Vec<Test<'a>>> {
    let head = match file.suffix.as_str() {
        ".py" => &PY_TEST,
        ".go" => &GO_TEST,
        ".js" | ".mjs" | ".cjs" | ".ts" | ".tsx" | ".jsx" => &JS_TEST,
        ".rs" => &RS_TEST,
        _ => return Some(Vec::new()),
    };
    // Rust keeps its tests beside the code.
    if file.kind != Kind::Test && file.suffix != ".rs" {
        return Some(Vec::new());
    }
    let mut found = Vec::new();
    let holders = holders(&file.lines);
    let mut held = HashSet::new();
    for (start, line) in file.lines.iter().enumerate() {
        let Some(hit) = head.captures(line) else { continue };
        let marks = file.lines[..start].iter().rev().take_while(|line| line.trim_start().starts_with("#["));
        if file.suffix == ".rs" && !marks.clone().any(|line| RS_MARK.is_match(line)) {
            continue;
        }
        let stop = end(&file.lines, start, hit[1].len(), file.suffix == ".py");
        budget.spend(&file.lines[start..stop])?;
        let holder = holders[start];
        if held.insert(holder) {
            budget.spend(&file.lines[holder.0..holder.1])?;
        }
        // Values from a decorator or a fixture make another test of the same body.
        let decorated = start > 0 && file.lines[start - 1].trim_start().starts_with(['@', ')', ']']);
        let above = file.lines[..start].iter().rev().take_while(|line| decorated && !line.trim().is_empty());
        let above: Vec<&String> = above.collect();
        budget.spend(&file.lines[start - above.len()..start])?;
        let body = file.lines[start..stop].iter().map(String::as_str);
        let body = body.filter(|line| !line.trim().is_empty() && !is_comment(line.trim_start())).collect();
        found.push(Test { file, line: start + 1, name: hit[2].to_owned(), holder, body, above });
    }
    Some(found)
}

/// A statement in one or more pieces.
type Statement = Vec<String>;

/// The statements of a text: lines, joined while a bracket is open.
fn statements(lines: &[&str]) -> Vec<Statement> {
    let (mut found, mut open) = (Vec::new(), 0_isize);
    for line in lines {
        let bare = code(line);
        if open == 0 {
            found.push(Vec::new());
        }
        push(found.last_mut().expect("one is there"), line);
        open += bare.matches(['(', '[']).count().cast_signed() - bare.matches([')', ']']).count().cast_signed();
        open = open.max(0);
    }
    found
}

/// What the lines outside the tests say about names.
#[derive(Default)]
struct Names<'a> {
    /// What is said further out: by the package, the file or the class.
    outer: Option<&'a Names<'a>>,
    /// Names that hold the text of a source file or a document, or its path.
    text: BTreeSet<String>,
    /// Helpers of the tests that do nothing but read files and look at texts.
    helpers: BTreeSet<String>,
    /// Names that come from the program under test.
    program: BTreeSet<String>,
}

fn words(bare: &str) -> impl Iterator<Item = &str> {
    IDENT.find_iter(bare).map(|word| word.as_str())
}

fn assigned(names: &str) -> impl Iterator<Item = String> {
    names.split(',').map(|name| name.trim().rsplit('.').next().unwrap_or_default().to_owned())
}

fn has_literal(statement: &Statement, kind: &Pattern) -> bool {
    statement.iter().flat_map(|piece| literals(piece)).any(|literal| kind.is_match(literal))
}

/// The code of a statement without the root of the checkout.
fn rootless(statement: &Statement) -> Vec<String> {
    statement.iter().map(|piece| ROOT.replace_all(&code(piece), "").into_owned()).collect()
}

/// The calls that may do more than read a text.
fn other_calls(bare: &str) -> impl Iterator<Item = &str> {
    CALL.captures_iter(bare).map(|hit| hit.get(1).map_or("", |name| name.as_str())).filter(|call| {
        let listed = |list: &str| list.contains(&format!(" {call} "));
        !(listed(TEXT_CALLS) || listed(SYNTAX) || call.starts_with("assert"))
    })
}

/// The helpers, each with a hash of each call in it, that call nothing but listed names and each other. Each call is looked at once.
fn text_helpers(helpers: &[(&str, BTreeSet<u64>)]) -> BTreeSet<String> {
    let mut waiting: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut missing = Vec::new();
    for (number, (_, calls)) in helpers.iter().enumerate() {
        missing.push(calls.len());
        calls.iter().for_each(|call| waiting.entry(*call).or_default().push(number));
    }
    let mut ready: Vec<usize> = (0..helpers.len()).filter(|number| missing[*number] == 0).collect();
    let mut found = BTreeSet::new();
    while let Some(number) = ready.pop() {
        found.insert(helpers[number].0.to_owned());
        for caller in waiting.remove(&hash(helpers[number].0)).unwrap_or_default() {
            missing[caller] -= 1;
            if missing[caller] == 0 {
                ready.push(caller);
            }
        }
    }
    found
}

impl<'a> Names<'a> {
    fn inside(outer: &'a Names<'a>) -> Self {
        Self { outer: Some(outer), ..Self::default() }
    }

    fn any(&self, of: fn(&Self) -> &BTreeSet<String>, name: &str) -> bool {
        of(self).contains(name) || self.outer.is_some_and(|outer| outer.any(of, name))
    }

    fn holds_text(&self, name: &str) -> bool {
        self.any(|names| &names.text, name)
    }

    fn is_program(&self, name: &str) -> bool {
        self.any(|names| &names.program, name)
    }

    fn learn(&mut self, statement: &Statement) {
        let Some(hit) = statement.first().and_then(|piece| ASSIGNED.captures(piece)) else { return };
        let bare: Vec<String> = statement.iter().map(|piece| code(piece)).collect();
        let words = || bare.iter().flat_map(|piece| words(piece));
        if has_literal(statement, &PROSE_OR_SOURCE) || words().any(|word| self.holds_text(word)) {
            self.text.extend(assigned(&hit[1]));
        } else if words().any(|word| self.is_program(word)) || has_literal(statement, &SETTINGS) {
            self.program.extend(assigned(&hit[1]));
        }
    }

    /// The fields that the class around the test sets.
    fn in_holder(outer: &'a Names<'a>, test: &Test) -> Self {
        let mut names = Self::inside(outer);
        let lines: Vec<&str> = test.file.lines[test.holder.0..test.holder.1].iter().map(String::as_str).collect();
        for statement in statements(&lines).iter().filter(|statement| statement[0].trim_start().starts_with("self.")) {
            names.learn(statement);
        }
        names
    }

    /// The names that the files of one package say to each other. A file without a package stands alone.
    /// The files that would take too long to read are added to `unread`.
    fn of_package(package: &[&Tracked], budgets: &mut HashMap<&'a str, Share>, unread: &mut BTreeSet<String>) -> Self {
        let mut names = Self::default();
        let mut helpers: Vec<(&str, BTreeSet<u64>)> = Vec::new();
        for file in package {
            for (start, line) in file.lines.iter().enumerate() {
                let name = FUNCTION.captures(line).and_then(|hit| hit.get(1).or(hit.get(2)));
                if file.kind == Kind::Test
                    && let Some(name) = name.map(|name| name.as_str())
                {
                    let stop = end(&file.lines, start, width(line), file.suffix == ".py");
                    let budget = budgets.get_mut(file.name.as_str());
                    if budget.is_some_and(|budget| budget.spend(&file.lines[start..stop]).is_none()) {
                        unread.insert(file.name.clone());
                        break;
                    }
                    let mut body = pieces(file.lines[start..stop].iter().map(String::as_str));
                    body[0] = body[0].replacen(&format!("{name}("), "", 1);
                    let body = rootless(&body);
                    helpers.push((name, body.iter().flat_map(|piece| other_calls(piece)).map(hash).collect()));
                } else if file.kind == Kind::Code
                    && let Some(hit) = GO_NAME.captures(line)
                {
                    names.program.insert(hit[1].to_owned());
                }
            }
        }
        names.helpers = text_helpers(&helpers);
        names
    }

    /// The names that `file` says to its tests.
    fn of_file(outer: &'a Names<'a>, file: &Tracked, modules: &BTreeSet<&str>) -> Self {
        let mut names = Self::inside(outer);
        let lines: Vec<&str> = file.lines.iter().map(String::as_str).collect();
        for line in &lines {
            if let Some(hit) = GO_IMPORT.captures(line)
                && modules.contains(&hit[3])
            {
                names.program.insert(hit[3].to_owned());
            }
        }
        for statement in statements(&lines) {
            let python = file.suffix == ".py";
            let import = if python { &PY_IMPORT } else { &LOCAL_IMPORT };
            if statement.iter().any(|piece| import.is_match(piece)) {
                let bare: Vec<String> = statement.iter().map(|piece| code(piece)).collect();
                let words: Vec<&str> = bare.iter().flat_map(|piece| words(piece)).collect();
                if !python || words.iter().any(|word| modules.contains(word)) {
                    names.program.extend(words.into_iter().map(str::to_owned));
                }
            }
            if !statement[0].starts_with([' ', '\t']) {
                names.learn(&statement);
            }
        }
        names
    }
}

/// Whether the test does nothing but read a source file or a document and look for words in it.
fn reads_text(test: &Test, outer: &Names) -> bool {
    let mut names = Names::inside(outer);
    let mut read = false;
    for statement in statements(&test.body[1..]) {
        let bare = rootless(&statement);
        let words = || bare.iter().flat_map(|piece| words(piece));
        if bare.iter().flat_map(|piece| other_calls(piece)).any(|call| !names.any(|names| &names.helpers, call)) {
            return false;
        }
        // Two texts that must agree are a check.
        let texts: BTreeSet<&str> = words().filter(|word| names.holds_text(word)).collect();
        if bare.iter().any(|piece| EQUAL.is_match(piece)) && texts.len() > 1 {
            return false;
        }
        read |= has_literal(&statement, &PROSE_OR_SOURCE) || !texts.is_empty();
        names.learn(&statement);
        if words().any(|word| names.is_program(word)) {
            return false;
        }
    }
    read
}

/// The files whose names a Go test sees are those of its folder. A test in another language sees its own file.
fn package(file: &Tracked) -> &str {
    file.name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Why a line of a test proves nothing.
fn hollow_line(line: &str) -> Option<&'static str> {
    if OFF.is_match(line) && !REASON.is_match(line) {
        return Some("switched off");
    }
    if is_comment(line.trim_start()) {
        return None;
    }
    // What is in quotes is not a check: a test of a linter can hold one.
    let bare = code(line);
    let same = || SAME_SIDES.is_match(&bare) && SAME_SIDES.captures(line).is_some_and(|hit| hit[1] == hit[2]);
    (CANNOT_FAIL.is_match(&bare) || same()).then_some("cannot fail")
}

/// Why a test proves nothing. `twin` is whether another one has the same text.
fn why(test: &Test, twin: bool, names: &Names) -> Option<&'static str> {
    let inner = &test.body[1.min(test.body.len())..];
    // An assertion whose failure is caught and dropped cannot fail.
    let dropped = inner.windows(3).any(|rows| {
        rows[0].trim_start().contains("assert") && CATCHES_ALL.is_match(rows[1]) && rows[2].trim() == "pass"
    });
    let first = inner.iter().find(|line| !SETUP.is_match(line));
    let head = code(test.body[0]);
    let given = head.split_once('(').map_or("", |(_, given)| given.trim_start().trim_start_matches("self"));
    let python = test.file.suffix == ".py";
    let fixture = python && !given.trim_start_matches([',', ' ']).starts_with(')');
    // An import runs the module.
    let runs = |line: &&str| python && PY_IMPORT.is_match(line);
    let acts = || {
        fixture
            || inner.iter().any(runs)
            || pieces(inner.iter().copied()).iter().any(|piece| ACTS.is_match(&code(piece)))
    };
    if first.is_some_and(|line| OFF_FIRST.is_match(line) && !REASON.is_match(line)) {
        Some("switched off")
    } else if !inner.is_empty() && test.above.is_empty() && !acts() {
        Some("checks nothing")
    } else if dropped {
        Some("cannot fail")
    } else if !inner.is_empty() && twin {
        Some("the same as another test")
    } else {
        reads_text(test, names).then_some("reads only text")
    }
}

/// Add the tests that prove nothing to `found`. Returns the files whose tests would take too long to read, or nothing when the
/// budget ends.
pub(crate) fn find(files: &[Tracked], budget: &Budget, found: &mut Vec<Item>) -> Option<BTreeSet<String>> {
    let mut add = |file: &str, line: usize, text: &str| {
        budget.keep(160 + 2 * file.len() + text.len())?;
        found.push(Item::at(file, line, text));
        Some(())
    };
    let mut unread = BTreeSet::new();
    let mut shares: HashMap<&str, Share> =
        files.iter().map(|file| (file.name.as_str(), Share::of(file, budget))).collect();
    let code_files = files.iter().filter(|file| file.kind == Kind::Code);
    let modules: BTreeSet<&str> = code_files
        .flat_map(|file| file.name.split('/'))
        .map(|part| part.split('.').next().unwrap_or_default())
        .collect();
    let mut folders: HashMap<&str, Vec<&Tracked>> = HashMap::new();
    for file in files.iter().filter(|file| file.suffix == ".go") {
        folders.entry(package(file)).or_default().push(file);
    }
    let mut packages: HashMap<&str, Names> = HashMap::new();
    for file in files.iter().filter(|file| file.kind != Kind::Committed) {
        budget.work(2000 + 20 * file.name.len())?;
        if file.kind == Kind::Test {
            budget.work(WEIGHT * file.size())?;
            for (number, line) in file.lines.iter().enumerate() {
                if let Some(why) = hollow_line(line) {
                    add(&file.name, number + 1, &format!("{why}: {}", line.trim()))?;
                }
            }
        }
        let tests = shares.get_mut(file.name.as_str()).and_then(|share| tests(file, share));
        if budget.is_spent() {
            return None;
        }
        let Some(tests) = tests else {
            unread.insert(file.name.clone());
            continue;
        };
        if tests.is_empty() {
            continue;
        }
        let alone;
        let package = if file.suffix == ".go" {
            let folder = package(file);
            packages.entry(folder).or_insert_with(|| Names::of_package(&folders[folder], &mut shares, &mut unread))
        } else {
            alone = Names::of_package(&[file], &mut shares, &mut unread);
            &alone
        };
        let names = Names::of_file(package, file, &modules);
        let mut bodies: HashSet<u64> = HashSet::new();
        let mut held: HashMap<(usize, usize), Names> = HashMap::new();
        for test in &tests {
            let names = held.entry(test.holder).or_insert_with(|| Names::in_holder(&names, test));
            let body = pieces(test.body[1.min(test.body.len())..].iter().copied());
            let body: Vec<_> = body.iter().map(|piece| MESSAGE.replace_all(piece, "")).collect();
            let head = test.body[0].replacen(&test.name, "", 1);
            let twin = !bodies.insert(hash((test.holder.0, &test.above, head, body)));
            if let Some(why) = why(test, twin, names) {
                add(&file.name, test.line, &format!("{why}: {}", test.name))?;
            }
        }
        if budget.is_spent() {
            return None;
        }
    }
    Some(unread)
}
