//! What this version finds and version 2.1.0 does not. These items are a list of their own beside the floor, which `lib.rs`
//! finds as that version does: none of them pays for an item of the floor, and none is paid by one.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{
    CHECKOUT, GATE_ACTION, GITHUB, Item, Kind, LATER, Measured, SECURITY_SUPPRESSION, SKIP, SOURCE, SUPPRESSION, TODO,
    TOO_MUCH, Tracked,
    budget::Budget,
    can_run, copies, digest, hash, hollow, idle, is_code, lint_config, manifest,
    piece::{LIMIT, cost},
    printable, split_at, unpinned, workflow_shape,
};

/// What ends a line for YAML or for pip, besides the ends that `lines` knows.
pub(crate) const LINE_ENDS: [char; 9] =
    ['\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}'];
pattern!(FIXTURE, r"(^|/)(testdata|fixtures)/");
pattern!(
    MORE_SECURITY,
    r"(?i)\blgtm\s*\[|\bcodeql\s*\[|\bggignore\b|gitguardian:\s*ignore|trufflehog:\s*ignore|pragma:\s*allowlist\s+secret|\bterrascan:skip|kics-scan\s+(?:ignore|disable)|devskim:\s*ignore|\bgosec:\s*disable|bearer:disable|deepcode\s+ignore|semgrep:\s*ignore|hadolint\s+ignore=|\bsnyk:\s*ignore"
);
pattern!(
    MORE_SUPPRESSION,
    r"(?i)#!?\[cfg_attr\(.*\b(allow|expect)\(|(oxlint|tslint:|stylelint-|markdownlint-|rubocop:|swiftlint:|ktlint-|jshint |cspell:\s*)-?disable|yamllint disable(\s|$)|deno-lint-ignore|\b(skipcq|nopep8)\b|\b(mypy|pyrefly|ty|codespell|c8|v8|jshint)(:|\s)\s*ignore|(dprint|prettier|phpstan)-ignore|pylint:\s*skip-file|isort:\s*skip|(fmt|yapf|ruff):\s*(skip|disable)|\bcoverage:\s*ignore|pragma:\s*no (mutate|branch)|//\s*(revive|exhaustive):\s*(disable|ignore)"
);
// TOML reads such an escape in a quoted key as the character.
pattern!(ESCAPE, r"\\(?:u([0-9A-Fa-f]{4})|U([0-9A-Fa-f]{8})|x([0-9A-Fa-f]{2}))");
/// The name of the check that a repository requires.
const GATE_NAME: &str = "slopgate";
pattern!(CONTINUED, r"\\[\r\x{85}\x{2028}\x{2029}][ \t]*");
pattern!(NEEDS, r"\bneeds\.([\w-]+)");
/// The key of a link has this before its blob.
pub(crate) const LINK: &str = " link 120000 ";
/// Where the submodules come from. Nothing reads it: git can include any other file from there.
const MODULES: &str = ".gitmodules";
pattern!(PLAIN_KEY, r#"^["']?[\w-]+["']?\s*:(?:\s|$)"#);
pattern!(JOBS, r#"^["']?jobs["']?\s*:"#);
pattern!(IN_ONE_LINE, r#"^(?:[{?*&!]|["']?[\w-]+["']?\s*:\s*(?:[&!]\S*\s+)*\{\s*[^}\s])"#);
// A job that stands elsewhere, or in brackets that go on in the next line.
pattern!(ELSEWHERE, r"^[^#]*:\s+(?:[&!]\S*\s+)*(?:\*|\{\s*$)");
pattern!(JOB_NAME, r#"^["']?name["']?\s*:(.*)$"#);
// The container of a job, or the image of it or of a service. A bracket after the key opens a list of other keys.
pattern!(
    IMAGE,
    r#"(?:^["']?container|(?:^|[{,]\s*)["']?(image))["']?\s*:\s*(?:[&!]\S*\s+)*((?:\$\{\{[^{}]*\}\}|[^\s{},])*)"#
);
// The key of an image, or one that can be it, in a form that `IMAGE` does not read.
pattern!(
    ODD_IMAGE,
    r#"(?:^|[{,]\s*)(?:\?(?:\s|$)|\*\S+\s*:|(?:[&!]\S*\s+)+["']?image["']?\s*:|["']?image["']?\s*:\s*(?:[&!]\S*\s*)+$)"#
);
// The tag and the digest of an image that is a text in an expression, or that ends in one.
pattern!(REVISION, r#"(["'](?:[\w.-]+(?::\d+)?/)?[\w./-]+|\}\}[\w./-]*)(?::[\w.-]+)?(?:@\w+:\w+)?(["']|$)"#);
/// No honest line names so many images.
const MANY: usize = 50;
pattern!(ACTION_FILE, r"(?:^|/)action\.ya?ml$");
// A part of a container or of the services that stands elsewhere.
pattern!(ALIAS, r#"[:{,\[]\s*\*[^\s*]"#);
// The image of an action, and one that can be read: a file, or the address of an image.
pattern!(RUNS, r#"^["']?runs["']?\s*:"#);
pattern!(IMAGE_KEY, r#"^\?|image["']?\s*:"#);
pattern!(READ, r#"^["']?image["']?\s*:\s+["']?(?:docker://[\w./:@-]+|[\w./-]+)["']?(?:\s+#.*)?$"#);
// A key whose value is not in its line.
pattern!(BARE, r#"^["']?[\w-]+["']?\s*:\s*(?:[&!]\S*(?:\s+|$))*(?:#.*)?$"#);
pattern!(MATRIX_NAME, r#"^["']?\$\{\{ *matrix\.[\w.-]+ *\}\}["']?$"#);
// GitHub looks for the end of an expression outside its strings.
pattern!(EXPRESSION, r"\$\{\{(?:'[^']*'|[^'}]|\}[^}])*(?:\}\}|$)");
// The files in which GitHub reads a version and a runner. Any other file of the gate is compared as it is.
pattern!(GITHUB_READS, r"^\.github/(workflows/[^/]+|actions/(.+/)?action)\.ya?ml$");
pattern!(WORKFLOW, r"^\.github/workflows/[^/]+\.ya?ml$");

/// The text with each character that an escape names.
pub(crate) fn unescaped(text: &str) -> Cow<'_, str> {
    ESCAPE.replace_all(text, |found: &regex::Captures| {
        let digits = found.iter().skip(1).flatten().next().map_or("", |digits| digits.as_str());
        u32::from_str_radix(digits, 16).ok().and_then(char::from_u32).map(String::from).unwrap_or_default()
    })
}

/// Follows the texts in quotes and in brackets of YAML. A line that starts in one can look like a key.
#[derive(Default)]
struct Texts {
    quote: Option<char>,
    depth: usize,
    /// Whether this is in a text without quotes, in which a quote opens nothing. In brackets it can go on in the next line.
    plain: bool,
    /// The column of the key whose value starts in its line, so that what stands deeper belongs to it.
    value: Option<usize>,
}

impl Texts {
    /// Read a line, and say whether it starts in such a text.
    fn go_on(&mut self, line: &str) -> bool {
        let inside = self.quote.is_some() || self.depth > 0;
        let blank = |c: char| matches!(c, ' ' | '\t');
        let rest = line.trim_start_matches(blank);
        let column = line.len() - rest.len();
        if rest.is_empty() || (!inside && (rest.starts_with('#') || self.value.is_some_and(|value| column > value))) {
            return inside;
        }
        // Whether a value can start here, the column of its key, and that of the last word.
        let (mut start, mut key, mut word) = (!self.plain, column.saturating_sub(1), column);
        let (mut before, mut chars) = (' ', rest.char_indices().peekable());
        while let Some((at, c)) = chars.next() {
            let next = chars.peek().map_or(' ', |(_, next)| *next);
            match (self.quote, c) {
                (Some('"'), '\\') => _ = chars.next(),
                (Some('\''), '\'') if next == '\'' => _ = chars.next(),
                (Some(quote), _) => self.quote = self.quote.filter(|_| c != quote),
                (None, '#') if blank(before) || !self.plain => break,
                (None, '-' | '?') if start && blank(next) => key = column + at,
                (None, '&' | '!') if start => while chars.next_if(|(_, c)| !blank(*c)).is_some() {},
                (None, ':')
                    if blank(next) || (self.depth > 0 && (matches!(before, '"' | '\'') || ",[]{}".contains(next))) =>
                {
                    (start, key, self.plain) = (true, word, false);
                }
                (None, '[' | '{') if start || self.depth > 0 => {
                    (start, self.depth, self.plain) = (true, self.depth + 1, false);
                }
                (None, ']' | '}') if self.depth > 0 => {
                    (start, self.depth, self.plain) = (false, self.depth - 1, false);
                }
                (None, ',') if self.depth > 0 => (start, self.plain) = (true, false),
                _ if start && !blank(c) => {
                    self.quote = Some(c).filter(|c| matches!(c, '"' | '\''));
                    (start, word, self.plain) = (false, column + at, self.quote.is_none());
                }
                _ => {}
            }
            before = c;
        }
        self.plain &= self.depth > 0;
        self.value = (!start && !inside).then_some(key);
        inside
    }
}

/// One job of a workflow: its name with the line, a hash of the lines of that name and of the matrix, the jobs that these need,
/// whether they have an alias, and a hash of all its lines.
#[derive(Default)]
struct Job {
    id: String,
    line: usize,
    name: Option<(usize, String)>,
    made: DefaultHasher,
    needs: BTreeSet<String>,
    alias: bool,
    open_matrix: bool,
    images: BTreeSet<String>,
    /// Whether an image is not in its line, and whether it can stand outside of the job.
    unread: bool,
    outside: bool,
    /// Whether a key is not plain, and whether it is an alias.
    odd: Option<bool>,
    /// Whether nobody can say which lines are the keys.
    unsure: bool,
    text: DefaultHasher,
}

/// The images that a line in the container or the services of a job names, each as an item that no image of a step pays for.
/// Nothing when one is not in this line.
fn images_in(key: &str) -> Option<Vec<String>> {
    // Each of them can read the rest of the line again.
    if key.matches("image").count() > MANY {
        return None;
    }
    let mut found = Vec::new();
    for hit in IMAGE.captures_iter(key) {
        if hit[2].matches(['"', '\'']).count() % 2 == 1 {
            return None;
        }
        let image = hit[2].trim_matches(['"', '\'']);
        // A dollar at the end is an expression that this does not follow.
        if image.is_empty() || image.starts_with(['#', '|', '>']) || image.ends_with('$') {
            // The keys of a container can start in the next line, and the name of an image may not.
            if hit.get(1).is_some() || image.ends_with('$') {
                return None;
            }
            continue;
        }
        // Without the digest and the tag, as for an image that a step uses.
        let name = manifest::untagged(image.strip_prefix("docker://").unwrap_or(image));
        found.push(format!("action:docker://{name} of a job"));
        // A cut in an expression leaves out an image that it can name. No older item has a quote there and no blank.
        if name.matches("${{").count() > name.matches("}}").count() {
            let image = REVISION.replace_all(image, "$1$2").replace(|c: char| c.is_whitespace() || c.is_control(), "");
            found.push(format!("action:\"docker://{image}\""));
        }
    }
    Some(found)
}

/// The jobs of a workflow, or nothing when a key in it is not written out, so that nobody can say what the jobs are.
///
/// When the first key is at the left edge, all keys beside it are, and then the only line there with `jobs` is the key.
fn jobs(text: &[String]) -> Option<Vec<Job>> {
    let mut rows = text.iter().flat_map(|line| line.split(LINE_ENDS));
    let root =
        rows.find(|row| !matches!(row.trim_ascii_start().as_bytes(), [] | [b'#', ..]) && row.trim_end() != "---");
    if root.is_some_and(|root| !PLAIN_KEY.is_match(root)) {
        return None;
    }
    let mut jobs: Vec<Job> = Vec::new();
    // The columns of the jobs and of the keys of one job. A string can go on further left, so nothing resets the first.
    let (mut inside, mut first, mut keys, mut strategy, mut named) = (false, None, usize::MAX, false, false);
    // Whether the lines belong to the container or the services of the job, the column of the names of the services, and whether
    // the value of the last of these keys has to come.
    let (mut runs, mut services, mut bare) = (false, None, false);
    let mut texts = Texts::default();
    let lines = text.iter().enumerate();
    for (number, line) in lines.flat_map(|(number, line)| line.split(LINE_ENDS).map(move |line| (number, line))) {
        let goes_on = texts.go_on(line);
        let key = unescaped(line.trim_start_matches(' '));
        let column = line.len() - line.trim_start_matches(' ').len();
        if key.is_empty() || key.starts_with('#') {
            continue;
        }
        let mut top = false;
        if column == 0 {
            // Such a line can hold a whole job, or a key that is not written out.
            let here = JOBS.is_match(&key);
            if key.starts_with(['{', '?', '*', '&', '!']) || (here && (inside || IN_ONE_LINE.is_match(&key))) {
                return None;
            }
            inside |= here;
            if here && ELSEWHERE.is_match(&key) {
                // Without a name it can have each.
                jobs.push(Job { line: number, ..Job::default() });
            }
        } else if inside && column <= *first.get_or_insert(column) {
            if IN_ONE_LINE.is_match(&key) {
                return None;
            }
            (keys, strategy, named, runs) = (usize::MAX, false, false, false);
            let id = key.split(':').next().unwrap_or_default().trim_matches(['"', '\'', ' ']).to_owned();
            jobs.push(Job { id, line: number, unsure: goes_on || ELSEWHERE.is_match(&key), ..Job::default() });
        } else if inside && column <= keys && !key.starts_with('-') {
            if key.starts_with(['?', '*', '&', '!']) {
                return None;
            }
            let ends = column == keys && !(strategy || named || runs) && key.starts_with([']', '}']);
            jobs.last_mut()?.unsure |= (goes_on && !ends) || key.starts_with('{');
            keys = column;
            let plain = key.trim_start_matches(['"', '\'']);
            strategy = plain.starts_with("strategy");
            services = plain.starts_with("services").then_some(usize::MAX);
            runs = services.is_some() || plain.starts_with("container");
            top = runs;
            let name = JOB_NAME.captures(&key).map(|found| (number, found[1].trim().to_owned()));
            named = name.is_some();
            if named && std::mem::replace(&mut jobs.last_mut()?.name, name).is_some() {
                return None;
            }
        }
        if let Some(job) = jobs.last_mut() {
            line.hash(&mut job.text);
            if runs {
                let images = images_in(&key);
                job.outside |= ALIAS.is_match(&key);
                job.unread |= job.outside || images.is_none() || (bare && !PLAIN_KEY.is_match(&key));
                job.odd = job.odd.max(ODD_IMAGE.is_match(&key).then(|| key.contains('*')));
                // A container and a service can be only an image.
                let whole = top && services.is_some();
                if !top && services == Some(usize::MAX) {
                    services = Some(column);
                }
                let holds = top || services == Some(column);
                bare = holds && BARE.is_match(&key);
                job.unread |= holds && !bare && (whole || images.iter().all(Vec::is_empty));
                job.images.extend(images.into_iter().flatten());
            }
            job.open_matrix |= strategy && key.contains(['$', '*']);
            if strategy || named {
                key.hash(&mut job.made);
                job.needs.extend(NEEDS.captures_iter(&key).map(|job| job[1].to_owned()));
                job.alias |= key.contains('*');
            }
        }
    }
    // An empty file is no workflow.
    (inside || root.is_none()).then_some(jobs)
}

/// The job names that are known only when the workflow runs, and could be that of the gate then: for each the line and what
/// the name is made of. When nobody can say where that ends, it is the whole text.
fn open_job_names(text: &[String]) -> Option<Vec<(usize, String)>> {
    let jobs = jobs(text)?;
    let open_matrix = jobs.iter().any(|job| job.open_matrix);
    let of: HashMap<&str, u64> = jobs.iter().map(|job| (job.id.as_str(), job.text.finish())).collect();
    let whole = std::cell::OnceCell::new();
    let mut found = Vec::new();
    let whole = || *whole.get_or_init(|| hash(text));
    if let Some(job) = jobs.iter().find(|job| job.unsure) {
        found.push((job.line + 1, format!("nobody can say where the keys of a job are {:016x}", whole())));
    }
    let mut quoted = false;
    for job in &jobs {
        let (number, name) = job.name.as_ref().map_or((&job.line, &job.id), |(number, name)| (number, name));
        // In single quotes a quote is written two times.
        let open = could_be_gate(name);
        if !open && !quoted && name.contains("''") && could_be_gate(&name.replace("''", "'")) {
            // One item for the whole file, so that each edit of it is another one.
            quoted = true;
            found.push((number + 1, format!("a job can get the name of the gate: {name} {}", digest(text))));
        }
        if !open || !(open_matrix || !MATRIX_NAME.is_match(name)) {
            continue;
        }
        let needed: BTreeSet<u64> = job.needs.iter().filter_map(|job| of.get(job.as_str()).copied()).collect();
        // An alias, or a text that goes on in a way that `jobs` does not follow.
        let elsewhere = name.is_empty()
            || name.starts_with(['#', '*', '&', '!', '|', '>'])
            || job.alias
            || name.matches("${{").count() != name.matches("}}").count()
            || name.matches('"').count() % 2 == 1
            || name.matches('\'').count() % 2 == 1;
        let made = if elsewhere { whole() } else { hash((job.made.finish(), needed)) };
        found.push((number + 1, format!("a job can get the name of the gate: {name} {made:016x}")));
    }
    Some(found)
}

/// Whether a job name has the letters of the gate in another case, or can become that name when it has an expression or is not
/// in its line.
fn could_be_gate(name: &str) -> bool {
    let blank = |c: char| c.is_whitespace() || matches!(c, '"' | '\'');
    if name.trim_matches(blank).is_empty() || name.starts_with(['#', '*', '&', '!', '|', '>']) {
        return true;
    }
    let name = name.to_ascii_lowercase();
    let parts: Vec<&str> = EXPRESSION.split(name.trim_start_matches(['"', '\''])).collect();
    let [first, middle @ .., last] = &parts[..] else {
        return manifest::uncommented(&name).trim_matches(blank) == GATE_NAME;
    };
    let last = manifest::uncommented(last).trim_end_matches(blank);
    let rest = GATE_NAME.strip_prefix(*first).and_then(|rest| rest.strip_suffix(last));
    rest.is_some_and(|rest| middle.iter().try_fold(rest, |rest, part| Some(rest.split_once(*part)?.1)).is_some())
}

/// The lines, joined where one ends in a backslash. One that gets too long is empty here and goes to `long`.
fn joined(lines: &[String], long: &mut Vec<(usize, u64)>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut open, mut starts) = (false, Vec::new());
    for (number, line) in lines.iter().enumerate() {
        let line = CONTINUED.replace_all(line, "");
        let part = line.strip_suffix('\\').unwrap_or(&line);
        match found.last_mut().filter(|_| open) {
            Some(last) => last.push_str(part.trim_start_matches([' ', '\t'])),
            None => {
                found.push(part.to_owned());
                starts.push(number);
            }
        }
        open = part.len() < line.len();
    }
    for (number, line) in starts.into_iter().zip(&mut found).filter(|(_, line)| line.len() >= LIMIT) {
        long.push((number, hash(&*line)));
        line.clear();
    }
    found
}

/// The items of a file that belongs to the gate, or has a job that could take the name of its check.
fn gate(file: &Tracked, lines: &[String], executable: bool, long: &mut Vec<(usize, u64)>) -> Vec<Item> {
    if !can_run(&file.name) {
        return Vec::new();
    }
    let joined = joined(lines, long);
    // In a script the backslash joins nothing for YAML, so both readings count.
    let workflow = WORKFLOW.is_match(&file.name);
    let open = if workflow { open_job_names(&joined).zip(open_job_names(lines)) } else { Some(Default::default()) };
    if !file.name.starts_with(GATE_ACTION)
        && !joined.iter().any(|line| unescaped(line).contains(GATE_NAME))
        && let Some((one, two)) = open
    {
        let found: BTreeSet<(usize, String)> = one.into_iter().chain(two).collect();
        let item = |(line, key): (usize, String)| {
            let shown = key.rsplit_once(' ').map_or(&key[..], |(shown, _)| shown);
            Item::at(&file.name, line, shown).keyed(&key)
        };
        return found.into_iter().map(item).collect();
    }
    // The key holds the shape itself, so two files share it only when they have the same shape.
    let text = GITHUB_READS.is_match(&file.name) && !file.lines.iter().any(|line| line.contains('\u{fffd}'));
    let shape = if text { workflow_shape(&file.lines) } else { format!("bytes {:016x}", file.raw) };
    let item = Item::at(&file.name, 0, &format!("workflow {:016x}", hash(&shape)));
    let mut found = vec![item.keyed(&format!("workflow {shape:?}"))];
    found.extend(file.marked.then(|| Item::at(&file.name, 0, "starts with a byte order mark")));
    found.extend(executable.then(|| Item::at(&file.name, 0, "is executable")));
    found
}

/// The images that an action itself runs in.
fn own_images(lines: &[String]) -> Vec<String> {
    let named = lines.iter().filter(|line| line.contains("docker://"));
    let named: Vec<_> = named.map(|line| images_in(line.trim_start())).collect();
    let unread = named.contains(&None);
    // Another reader ends a line where `named` does not.
    let split = lines.iter().any(|line| line.contains(LINE_ENDS));
    let mut found: Vec<String> = named.into_iter().flatten().flatten().collect();
    let rows = lines.iter().flat_map(|line| line.split(LINE_ENDS));
    let rows = rows.map(|row| (row.len() - row.trim_start_matches(' ').len(), row.trim()));
    let rows: Vec<_> = rows.filter(|(_, key)| !key.is_empty() && !key.starts_with('#') && *key != "---").collect();
    // As in `jobs`: beside a first key at the left edge are all others, so the only `runs` there is the key.
    let plain =
        rows.first().is_some_and(|row| row.0 == 0) && rows.iter().all(|row| row.0 > 0 || PLAIN_KEY.is_match(row.1));
    let next = |at: usize| rows.get(at + 1).filter(|row| PLAIN_KEY.is_match(row.1));
    let mut runs = (0..rows.len()).filter(|at| rows[*at].0 == 0 && RUNS.is_match(rows[*at].1));
    let (first, other) = (runs.next().filter(|at| plain && BARE.is_match(rows[*at].1)), runs.next());
    // The column of the keys below it. Without one, each image could be that of the action.
    let below = first.filter(|_| other.is_none()).and_then(|at| Some((at, next(at)?.0)));
    let unread = unread
        || rows.iter().enumerate().any(|(at, (column, key))| {
            let own = below.is_none_or(|(runs, below)| at >= runs && *column == below);
            let read =
                if BARE.is_match(key) { next(at).is_some() } else { READ.is_match(key) && images_in(key).is_some() };
            own && (split || !read) && IMAGE_KEY.is_match(&unescaped(key))
        });
    found.extend(unread.then(|| format!("action:the image of the action is not in its line {:016x}", hash(lines))));
    found
}

/// The dependencies beside the floor, each with the first file that has it.
#[derive(Default)]
struct Deps<'a> {
    /// By the key with where the name of the file ends in it.
    all: BTreeMap<(String, usize), &'a str>,
    /// Those that version 2.4.0 finds, by the key that it gives them.
    old: BTreeMap<String, &'a str>,
}

/// The dependencies that `file` declares in a way that version 2.1.0 does not read. It is also read as one with each name in
/// `roles`.
fn dependencies(file: &Tracked, roles: Option<&BTreeSet<&str>>, odd: Option<&[String]>) -> Vec<String> {
    let texts = || std::iter::once(&file.lines[..]).chain(odd);
    // No item of such a file pays for one of an older version in a file with another name.
    let is_new = manifest::is_late(&file.name) || manifest::is_cargo_setting(&file.name);
    let found = texts().flat_map(|lines| manifest::more(&file.name, lines));
    let found = found.map(move |dep| if is_new { dep.trim_end_matches('\n').to_owned() + "\n" } else { dep });
    // The floor has those of the text as it is.
    let known = odd.into_iter().map(|lines| manifest::dependencies(&file.name, lines));
    let roles = roles.into_iter().flatten().filter(|_| !manifest::is_list(&file.name));
    let read = |(role, lines)| manifest::more(role, lines).into_iter().chain(manifest::dependencies(role, lines));
    let named = roles.flat_map(|role| texts().map(move |lines| (*role, lines))).flat_map(read);
    // No older version reads a file for what another one says of it.
    let named = named.map(|dep| printable(dep.trim_end_matches('\n')) + " in a file that another one names\n");
    // `gate` compares a workflow without known jobs as a whole. It reads no images, so none of them changes what it finds.
    let jobs = WORKFLOW.is_match(&file.name).then(|| jobs(&file.lines)).flatten().unwrap_or_default();
    let whole = if jobs.is_empty() { 0 } else { hash(&file.lines) };
    let images = jobs.into_iter().flat_map(|job| {
        let text = |far| hash((job.text.finish(), if far { whole } else { 0 }));
        let unread = job.unread.then(|| (job.id, text(job.outside)));
        let unread = unread.map(|(id, text)| format!("action:an image of the job {id} is not in its line {text:016x}"));
        let odd = job.odd.map(|far| format!("action:\"a-key-near-an-image-of-a-job-is-not-plain-{:016x}\"", text(far)));
        job.images.into_iter().chain(unread).chain(odd)
    });
    // The image that an action itself runs in.
    let own = if ACTION_FILE.is_match(&file.name) { own_images(&file.lines) } else { Vec::new() };
    // A step can hold any text, but no end of a line, so none of them is the image of a job. Version 2.4.0 has none that
    // starts with a quote.
    let images =
        images.chain(own).map(|image| if image.starts_with("action:\"") { image + "\n" } else { image + LATER });
    found.chain(known.flatten().map(|dep| printable(&dep))).chain(named).chain(images).collect()
}

/// Whether version 2.5.0 does not read this file at all.
fn is_newly_read(name: &str) -> bool {
    manifest::is_late(name) && !crate::TEST.is_match(name)
}

/// Whether copies in this file count. Samples that tests read look alike on purpose.
fn is_searched(file: &Tracked) -> bool {
    file.kind == Kind::Test && SOURCE.contains(&file.suffix.as_str()) && !FIXTURE.is_match(&file.name)
}

/// The additions so far, and what the search for them may still take.
struct Found {
    items: BTreeMap<&'static str, Vec<Item>>,
    budget: Budget,
}

impl Found {
    fn add(&mut self, metric: &'static str, item: Item) -> Option<()> {
        let shown = item.shown.as_ref().map_or(0, String::len);
        self.budget.keep(160 + item.key.len() + shown + item.file.len())?;
        self.items.entry(metric).or_default().push(item);
        Some(())
    }

    /// A file that nobody can read. Another blob of code, of a manifest or of a link is another item, because nobody has seen
    /// what an edit adds.
    fn hide(&mut self, name: &str, why: &str, blobs: &BTreeMap<&str, &str>) -> Option<()> {
        let blob = blobs.get(name).copied().unwrap_or_default();
        let odd = !blob.starts_with("100") || name == MODULES || matches!(why, "manifest" | "pointer");
        let key = if is_code(name) && !odd {
            format!("{why} {blob}")
        } else {
            format!("{} {why} {}", printable(name), if odd { blob } else { "" })
        };
        let item = Item { key, ..Item { shown: Some(Item::unread(name).key), ..Item::unread(name) } };
        let is_new = is_newly_read(name) || why == "pointer" || (why == "archived" && !manifest::is_manifest(name));
        self.add("unmeasured_files", if is_new { item.newer() } else { item })
    }

    /// A line that no pattern reads. Another text in it is another item.
    fn too_long(&mut self, name: &str, number: usize, text: u64) -> Option<()> {
        let item = Item::at(name, number + 1, "a line too long to read");
        let item = item.keyed(&format!("a line too long to read {text:016x}"));
        self.add("unmeasured_files", if is_newly_read(name) { item.newer() } else { item })
    }

    /// What one file has: marks, settings, dependencies, the gate, packages and code that does nothing.
    fn in_file<'a>(
        &mut self,
        file: &'a Tracked,
        blob: &str,
        roles: Option<&BTreeSet<&str>>,
        deps: &mut Deps<'a>,
        pins: &mut Vec<manifest::Pin>,
    ) -> Option<()> {
        let late = file.kind == Kind::Late;
        let odd = split_at(&file.lines, |c| LINE_ENDS.contains(&c));
        self.budget.work(1500 * odd.as_ref().map_or(0, Vec::len))?;
        let split = split_at(&file.lines, |c| c == '\r');
        let lines = split.as_ref().unwrap_or(&file.lines);
        if file.kind != Kind::Test && (!late || manifest::is_late(&file.name)) {
            for dep in dependencies(file, roles, odd.as_deref()) {
                let (dep, end) = dep.split_at(dep.trim_end_matches('\n').len());
                let name =
                    if dep.starts_with("action:") { String::new() } else { format!("{}: ", printable(&file.name)) };
                let key = format!("{name}{}{end}", printable(dep));
                self.budget.keep(100 + key.len())?;
                // Another file can make the same key when its name holds a part of this text.
                if end != "\n" {
                    deps.old.entry(key.trim_end_matches('\n').to_owned()).or_insert(&file.name);
                }
                deps.all.entry((key, name.len())).or_insert(&file.name);
            }
            let new = manifest::pins(&file.name, lines);
            self.budget.keep(new.iter().map(|pin| 300 + 2 * (pin.action.len() + file.name.len())).sum())?;
            pins.extend(new);
        }
        // A mark in a `go.work` turns nothing off, and it would pay for one in code.
        if is_newly_read(&file.name) {
            return Some(());
        }
        let known = if late { Vec::new() } else { lint_config(&file.name, lines, false) };
        let known: BTreeSet<usize> = known.into_iter().collect();
        for number in lint_config(&file.name, lines, true).into_iter().filter(|number| !known.contains(number)) {
            self.add("lint_config", Item::at(&file.name, number + 1, lines[number].trim()))?;
        }
        let mut long = Vec::new();
        for item in gate(file, lines, blob.starts_with("100755"), &mut long) {
            self.add("gate_workflow", item)?;
        }
        for (number, line) in file.lines.iter().enumerate() {
            // The key has only the mark and what it says, so an edit of the code beside it changes nothing.
            let item = |mark: Option<regex::Match>| {
                let said = mark.map_or(&line[..], |found| &line[found.start()..]);
                let said = said.split("*/").next().unwrap_or(said).split("-->").next().unwrap_or(said).trim();
                Item::at(&file.name, number + 1, line.trim()).keyed(said)
            };
            let (security, other) = (SECURITY_SUPPRESSION.is_match(line), SUPPRESSION.is_match(line));
            if if security { late } else { MORE_SECURITY.is_match(line) } {
                let mark = if security { SECURITY_SUPPRESSION.find(line) } else { MORE_SECURITY.find(line) };
                self.add("security_suppressions", item(mark))?;
            } else if !security && if other { late } else { MORE_SUPPRESSION.is_match(line) } {
                self.add(
                    "suppressions",
                    item(if other { SUPPRESSION.find(line) } else { MORE_SUPPRESSION.find(line) }),
                )?;
            }
            if late && TODO.is_match(line) {
                self.add("todo_markers", item(TODO.find(line)))?;
            }
        }
        for (line, package) in unpinned::find(file, &mut long) {
            let item = Item::at(&file.name, line, &package.replace('\n', ""));
            self.add("unpinned_packages", if package.contains('\n') { item.newer() } else { item })?;
        }
        // The gate and the shell can join the same lines.
        long.sort_unstable();
        long.dedup_by_key(|(number, _)| *number);
        long.into_iter().try_for_each(|(number, text)| self.too_long(&file.name, number, text))?;
        let program = is_code(&file.name) && !matches!(file.suffix.as_str(), ".sh" | ".bash");
        if program && matches!(file.kind, Kind::Code | Kind::Test) && !FIXTURE.is_match(&file.name) {
            for item in idle::find(file) {
                self.add("idle_code", item)?;
            }
        }
        Some(())
    }

    /// Everything, the cheap parts first. Nothing when the budget ends before.
    fn fill(
        &mut self,
        files: &mut [Tracked],
        unread: &[(String, &'static str)],
        blobs: &BTreeMap<&str, &str>,
        measured: &mut Measured,
    ) -> Option<()> {
        let mut code = measured.of("unmeasured_files").iter().filter(|item| is_code(&item.file));
        code.try_for_each(|item| self.hide(&item.file, "unread", blobs))?;
        unread.iter().try_for_each(|(name, why)| self.hide(name, why, blobs))?;
        // The files of a submodule are in another repository. In `blobs` it has its commit only in `.github/`.
        let modules = blobs.iter().filter(|(_, blob)| blob.starts_with("160000")).map(|(name, _)| *name);
        let mut modules = modules.filter(|name| name.starts_with(GITHUB) || !SKIP.is_match(name));
        modules.try_for_each(|name| self.hide(name, "submodule", blobs))?;
        if blobs.contains_key(MODULES) {
            self.hide(MODULES, "addresses", blobs)?;
        }
        self.once(files, measured)?;

        // From here on each line is short.
        for file in &mut *files {
            self.budget.work(
                5000 + 20 * file.name.len() + file.lines.iter().map(|line| cost(line.len().min(LIMIT))).sum::<usize>(),
            )?;
            if !matches!(file.kind, Kind::Test | Kind::Late) && !manifest::is_readable(&file.name, &file.lines) {
                self.hide(&file.name, "manifest", blobs)?;
            }
            for (number, line) in file.lines.iter_mut().enumerate().filter(|(_, line)| line.len() >= LIMIT) {
                self.too_long(&file.name, number, hash(&*line))?;
                *line = String::new();
            }
        }
        let files = &*files;
        let listed = manifest::listed(files, &self.budget)?;
        let mut deps = Deps::default();
        for file in files {
            self.in_file(
                file,
                blobs.get(file.name.as_str()).copied().unwrap_or_default(),
                listed.get(&file.name),
                &mut deps,
                &mut measured.pins,
            )?;
        }
        let hidden = manifest::go_hidden(files, &self.budget)?;
        deps.old.extend(hidden.iter().map(|(key, file)| (key.clone(), *file)));
        deps.all.extend(hidden.into_iter().map(|(key, file)| ((key, printable(file).len() + 2), file)));
        let known: HashSet<&str> = measured.of("dependencies").iter().map(|item| item.key.as_str()).collect();
        // The name of a package can hold any text, and with a blank it is not the one that another item has.
        let is_known = |key: &str| known.contains(key) && !key.contains(" from ");
        for ((key, _), file) in deps.all.into_iter().filter(|((key, _), _)| !is_known(key)) {
            let old = key.trim_end_matches('\n');
            let is_old = !is_known(old) && (key.len() == old.len() || key.ends_with(LATER));
            // Of the files with the same key, that version knows only the first.
            let is_old = is_old && deps.old.get(old) == Some(&file);
            let shown = key.ends_with('\n').then(|| key.trim_end_matches('\n').to_owned());
            self.add("dependencies", Item { key, shown, file: file.to_owned(), line: 0, is_old })?;
        }

        let Self { items, budget } = self;
        let hollow = items.entry("hollow_tests").or_default();
        for name in hollow::find(files, budget, hollow)? {
            self.hide(&name, "endless", blobs)?;
        }
        self.copied(files, measured)
    }

    /// The marks of one text of each file, for a repository in which some file has two.
    fn once(&self, files: &[Tracked], measured: &mut Measured) -> Option<()> {
        let committed: HashMap<&str, &Tracked> =
            files.iter().filter(|file| file.kind == Kind::Committed).map(|file| (file.name.as_str(), file)).collect();
        if committed.is_empty() {
            return Some(());
        }
        for metric in ["security_suppressions", "suppressions", "lint_config", "todo_markers"] {
            let mut seen = HashSet::new();
            let doubled = |item: &&Item| {
                let line = committed.get(item.file.as_str()).and_then(|file| file.lines.get(item.line - 1));
                line.is_some_and(|line| Item::at(&item.file, item.line, line.trim()).key == item.key)
            };
            let all = measured.of(metric);
            self.budget.keep(all.iter().map(|item| 160 + item.key.len() + item.file.len()).sum())?;
            let once = all.iter().filter(|item| !(doubled(item) && seen.insert((&item.file, item.line))));
            let once = once.cloned().collect();
            measured.plain.insert(metric, once);
        }
        Some(())
    }

    /// The copies in the tests.
    fn copied(&mut self, files: &[Tracked], measured: &mut Measured) -> Option<()> {
        let mut logic: Vec<copies::File> = Vec::new();
        for file in files.iter().filter(|file| is_searched(file)) {
            self.budget.work(1000 + 100 * file.size())?;
            let read = copies::File::of(file);
            self.budget.keep(read.size())?;
            logic.push(read);
        }
        for text in logic.iter().flat_map(copies::File::texts) {
            let uses = measured.texts.entry(text).or_default();
            *uses += 1;
            if *uses == 1 {
                self.budget.keep(40)?;
            }
        }
        measured.copies = copies::find(&logic, &self.budget)?;
        for (file, line) in copies::places(measured.copies.iter()) {
            let source = logic[file].source;
            self.add("duplicate_lines", Item::at(&source.name, line, source.lines[line - 1].trim()))?;
        }
        measured.copied_files = logic.iter().map(|file| file.source.name.clone()).collect();
        Some(())
    }
}

/// Add to `measured` what stands beside the floor. `unread` are the files that the floor does not count, each with the reason,
/// and `blobs` has the mode and the blob of each file, or only the mode of a submodule.
pub(crate) fn find(
    files: &mut [Tracked],
    unread: &[(String, &'static str)],
    blobs: &BTreeMap<&str, &str>,
    budget: Budget,
    measured: &mut Measured,
) {
    let mut found = Found { items: BTreeMap::new(), budget };
    if found.fill(files, unread, blobs, measured).is_none() {
        // What was found so far stays. Nobody has seen the rest, so any other entry in the index is another item.
        (measured.copies, measured.copied_files, measured.is_cut) = (Vec::new(), Vec::new(), true);
        let all = hash(blobs);
        let item = Item::at(CHECKOUT, 0, TOO_MUCH).keyed(&format!("{TOO_MUCH} {all:016x}"));
        found.items.entry("unmeasured_files").or_default().push(item);
    }
    found.items.values_mut().for_each(|found| found.sort());
    measured.more = found.items;
}
