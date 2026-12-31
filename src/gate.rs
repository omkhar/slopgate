//! Compare two measurements, and gate a pull request in GitHub Actions.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::{
    CHECKOUT, GATED, Item, Measured, Result, Tools, both,
    copies::{self, Copy, Row},
    git,
    manifest::{GATE, Pin},
    measure, printable,
};

/// A change to this metric fails in either direction: the gate may not be edited without a reason.
const FROZEN: &str = "gate_workflow";
const COPIES: &str = "duplicate_lines";
/// All full commits, and all other references. No name of a tag or a branch has a blank.
const COMMIT: &str = "a commit";
const LOOSE: &str = "no commit";
re!(VISIBLE, r"[^\p{Default_Ignorable_Code_Point}\p{Cc}\s\x{2800}]");
pattern!(VERSION, r"^v?\d+(?:\.\d+)*$");
pattern!(NUMBER, r"\d+");
const MAX_ANNOTATIONS: usize = 10;
/// How many items of one metric a report names, and how many characters of each. The verdict uses all.
const MAX_ITEMS: usize = 1000;
const MAX_TEXT: usize = 1000;
/// The additions that can move to another file with the code around them.
const MOVES: [&str; 6] =
    ["security_suppressions", "suppressions", "todo_markers", "hollow_tests", "idle_code", "unpinned_packages"];
/// GitHub drops a step summary above 1 MiB. The rest is for the lines around the list.
const MAX_PAGE: usize = 1_000_000;

/// What `compare` decided.
pub struct Verdict {
    /// The table and the new items, as markdown.
    pub report: String,
    /// The same for the step summary, which GitHub shows as a page: the text of the pull request is code in it.
    pub summary: String,
    /// Whether the change may merge.
    pub ok: bool,
    /// The new items of each metric that got worse, as many as a report names.
    pub new: Vec<(&'static str, Item)>,
}

/// The items of `ours` that `theirs` does not have, counting copies. Two are equal when `same` says the same of both.
fn minus<'a>(
    ours: impl IntoIterator<Item = &'a Item>,
    theirs: impl IntoIterator<Item = &'a Item>,
    same: fn(&Item) -> (&str, usize),
) -> Vec<&'a Item> {
    let mut left: HashMap<(&str, usize), usize> = HashMap::new();
    for item in theirs {
        *left.entry(same(item)).or_default() += 1;
    }
    let mut found = Vec::new();
    for item in ours {
        match left.get_mut(&same(item)) {
            Some(count) if *count > 0 => *count -= 1,
            _ => found.push(item),
        }
    }
    found
}

/// The items of `head` that `base` does not have. When they `move`, what left one file pays once for the same text in another.
fn came<'a>(base: &[&'a Item], head: &[&'a Item], moves: bool, same: fn(&Item) -> (&str, usize)) -> Vec<&'a Item> {
    let new = minus(head.iter().copied(), base.iter().copied(), same);
    if !moves {
        return new;
    }
    let text: fn(&Item) -> (&str, usize) =
        |item| (item.key.strip_prefix(&printable(&item.file)).unwrap_or(&item.key), 0);
    minus(new, minus(base.iter().copied(), head.iter().copied(), same), text)
}

/// The lines of the copies that the change made. Tests may repeat what they repeated before, and a line that the change
/// only moves is not new.
fn new_copies(head: &Measured, base: &Measured) -> HashSet<(usize, usize)> {
    let count = |side: &Measured, text: &u64| side.texts.get(text).copied().unwrap_or_default();
    let is_new = |text: &u64| count(base, text) < count(head, text).min(2);
    let made = |copy: &&Copy| {
        let rows: Vec<&Row> = copy.iter().filter(|row| row.texts.iter().any(is_new)).collect();
        copies::is_copy(&rows)
    };
    copies::places(head.copies.iter().filter(made))
}

/// The oldest and the newest version that the comments of each file name for the gate itself. What is no number counts as 0,
/// and a comment without a true version as an empty one.
fn gate_versions<'a>(side: &'a Measured, folder: &str) -> HashMap<&'a str, (Vec<u64>, Vec<u64>)> {
    let digits = |part: &str| part.split(|c: char| !c.is_ascii_digit()).next().and_then(|part| part.parse().ok());
    let read = |version: &String| version.split('.').map(|part| digits(part).unwrap_or_default()).collect::<Vec<u64>>();
    let mut found: HashMap<&str, Vec<Vec<u64>>> = HashMap::new();
    for pin in side.pins.iter().filter(|pin| pin.action == GATE) {
        let version = pin.versions.iter().filter(|_| !is_false(pin, folder)).map(read).max().unwrap_or_default();
        found.entry(&pin.file).or_default().push(version);
    }
    let ends = |mut all: Vec<Vec<u64>>| {
        all.sort_unstable();
        (all.first().cloned().unwrap_or_default(), all.pop().unwrap_or_default())
    };
    found.into_iter().map(|(file, all)| (file, ends(all))).collect()
}

/// Whether this is the pin of the version that runs and its comment names another one: then it says nothing. The runner holds
/// an action in a folder with the name of its commit.
fn is_false(pin: &Pin, folder: &str) -> bool {
    let is_own = |version: &String| concat!(env!("CARGO_PKG_VERSION"), ".").starts_with(&format!("{version}."));
    pin.action == GATE && folder.ends_with(&*pin.reference) && !pin.versions.iter().all(is_own)
}

/// The known actions that are at another commit while the comment still names an old version or lost it, and those that were
/// at a commit and now follow a tag or a branch.
fn moved<'a>(base: &Measured, head: &'a Measured) -> Vec<&'a Item> {
    // Without the pins of the base nobody can say what moved.
    if base.is_cut {
        return head.pins.iter().map(|pin| &pin.item).collect();
    }
    let known: HashSet<(&str, &str)> = base.pins.iter().map(|pin| (&*pin.action, &*pin.reference)).collect();
    let commits = || base.pins.iter().filter(|pin| pin.is_commit);
    let pinned: HashSet<&str> = commits().map(|pin| &*pin.action).collect();
    let named = commits().flat_map(|pin| pin.versions.iter().map(|version| (&*pin.action, &**version)));
    let named: HashSet<(&str, &str)> = named.collect();
    let majors = named.iter().filter_map(|(action, version)| Some((*action, version.split_once('.')?.0)));
    let majors: HashSet<(&str, &str)> = majors.collect();
    let said: HashSet<&str> = named.iter().map(|(action, _)| *action).collect();
    // How much more often each file uses an action at a commit, without one, and at each tag or branch. The checkout has no name.
    let mut grown: HashMap<(&str, &str, &str), isize> = HashMap::new();
    for (side, step) in [(base, -1), (head, 1)] {
        for pin in &side.pins {
            // A file with another name has the same uses as before, but one of a new tag or branch still counts.
            let (old, file) = (&*pin.item.file, &*pin.file);
            let (at, all) = if pin.is_commit { (COMMIT, "all commits") } else { (LOOSE, "") };
            let uses = [(all, old), (at, file), (at, ""), (&*pin.reference, file)];
            uses.into_iter().for_each(|(at, file)| *grown.entry((&*pin.action, at, file)).or_default() += step);
        }
    }
    let form = |pin: &Pin| NUMBER.replace_all(&pin.reference, "#").into_owned();
    let loose = base.pins.iter().filter(|pin| !pin.is_commit);
    let tags: HashSet<_> = loose.map(|pin| (&*pin.action, form(pin))).collect();
    // Dependabot leaves a comment as it is that has only the major version.
    let is_old = |pin: &&Pin| {
        let mut full = pin.versions.iter().filter(|version| version.contains('.')).peekable();
        match full.peek() {
            Some(_) => full.all(|version| named.contains(&(&*pin.action, &**version))),
            None => pin.versions.iter().any(|version| {
                let at = (&*pin.action, &**version);
                majors.contains(&at) && !named.contains(&at)
            }),
        }
    };
    // One place can name the version for all.
    let new = head.pins.iter().filter(|pin| !pin.versions.is_empty() && !is_false(pin, &head.folder) && !is_old(pin));
    let new: HashSet<(&str, &str)> = new.map(|pin| (&*pin.action, &*pin.reference)).collect();
    let is_moved = |pin: &&Pin| {
        let at = (&*pin.action, &*pin.reference);
        if pin.is_commit {
            return !known.contains(&at) && said.contains(at.0) && !new.contains(&at);
        }
        let file = &*pin.file;
        let more = |at, file| grown.get(&(&*pin.action, at, file)).copied().unwrap_or_default();
        // A use without a commit can go to another version, but it pays for no commit that went.
        let is_version = || VERSION.is_match(at.1) || tags.contains(&(at.0, form(pin)));
        let is_new = || !known.contains(&at) && (more("", &pin.item.file) > 0 || !is_version());
        let is_lost = || more(COMMIT, file) < 0 || (more(COMMIT, "") < 0 && more(LOOSE, file) > 0);
        pinned.contains(at.0) && more(at.1, file) > 0 && (is_lost() || is_new())
    };
    let (old, new) = (gate_versions(base, &head.folder), gate_versions(head, &head.folder));
    let is_lower =
        |file: &str| old.get(file).zip(new.get(file)).is_some_and(|(old, new)| new.0 < old.0 || new.1 < old.1);
    let lower = head.pins.iter().filter_map(|pin| pin.lower.as_deref()).filter(|item| is_lower(&item.file));
    head.pins.iter().filter(is_moved).map(|pin| &pin.item).chain(lower).collect()
}

/// What `head` has beside the floor and `base` has not, and for the gate what is gone. This decides alone: what the floor
/// gains or loses changes nothing here.
fn additions<'a>(base: &'a Measured, head: &'a Measured, metric: &str) -> (Vec<&'a Item>, Vec<&'a Item>) {
    let of = |side: &'a Measured| side.more.get(metric).map_or(&[][..], Vec::as_slice);
    if metric == COPIES {
        let new: HashSet<(&str, usize)> =
            new_copies(head, base).into_iter().map(|(file, line)| (head.copied_files[file].as_str(), line)).collect();
        return (of(head).iter().filter(|item| new.contains(&(item.file.as_str(), item.line))).collect(), Vec::new());
    }
    // Two items of files with odd names can have the same key. Version 2.4.0 did not tell them apart, and what it stops stays
    // stopped, so either comparison is enough.
    let moves = MOVES.contains(&metric);
    let all = |side: &'a Measured| of(side).iter().collect::<Vec<_>>();
    let old = |side: &'a Measured| of(side).iter().filter(|item| item.is_old).collect::<Vec<_>>();
    let mut new = came(&all(base), &all(head), moves, Item::identity);
    let old = came(&old(base), &old(head), moves, |item| (&item.key, 0));
    let known: HashSet<*const Item> = new.iter().map(|item| std::ptr::from_ref(*item)).collect();
    new.extend(old.into_iter().filter(|item| !known.contains(&std::ptr::from_ref(*item))));
    if metric == "dependencies" {
        new.extend(moved(base, head));
    }
    let plain = |side: &'a Measured| side.plain.get(metric).map_or(side.of(metric), Vec::as_slice);
    if plain(head).len() > plain(base).len() {
        new.extend(minus(plain(head), plain(base), Item::identity));
    }
    // An item with a line is a job name, and one that goes hides nothing.
    let mut gone = minus(of(base), of(head), Item::identity);
    gone.retain(|item| metric == FROZEN && item.line == 0);
    if metric == FROZEN && base.is_cut {
        // Nobody can say what went from a base that was not read to its end, so each change of it counts.
        let unread = |side: &'a Measured| side.more.get("unmeasured_files").map_or(&[][..], Vec::as_slice);
        let unread = minus(unread(base), unread(head), Item::identity);
        gone.extend(unread.into_iter().filter(|item| item.file == CHECKOUT));
    }
    (new, gone)
}

/// The start of a very long text.
fn cut(text: &str) -> String {
    text.char_indices().nth(MAX_TEXT).map_or_else(|| text.to_owned(), |(end, _)| format!("{}...", &text[..end]))
}

/// A text of the pull request as code, in which Markdown and GitHub read no mark, name, address or formula.
fn quoted(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    format!("{fence} {text} {fence}")
}

/// The files that the change only gave another name, or nearly so: the old name of each and the new one.
/// When git cannot say, there are none, and each addition in a new file is new.
#[must_use]
pub fn renames(root: &Path, base: &str, head: &str) -> HashMap<String, String> {
    // Without the option about submodules git follows what `.gitmodules` says about them.
    let options = ["-r", "-z", "-M90%", "-l500", "--ignore-submodules=none", "--diff-filter=R", "--name-status"];
    let out = git(root, &[&["diff-tree"], &options[..], &[base, head, "--"]].concat()).unwrap_or_default();
    let fields: Vec<&str> = out.split('\0').collect();
    fields.as_chunks::<3>().0.iter().map(|[_, old, new]| ((*old).to_owned(), (*new).to_owned())).collect()
}

/// Decide whether `head` may replace `base`. A metric in `allowed` may get worse.
#[must_use]
pub fn compare(base: &Measured, head: &Measured, allowed: &BTreeSet<String>, gated: &[&'static str]) -> Verdict {
    let mut report = "| metric | base | head | change | verdict |\n| --- | --- | --- | --- | --- |\n".to_owned();
    // The last field is how many items the line stands for.
    let mut listed: Vec<(&str, &str, String, usize)> = Vec::new();
    let (mut ok, mut named) = (true, Vec::new());
    let row = |metric: &str, before: usize, after: usize, word: &str| {
        format!("| {metric} | {before} | {after} | {:+} | {word} |\n", after.cast_signed() - before.cast_signed())
    };
    for &metric in gated {
        let (before, after) = (base.of(metric), head.of(metric));
        let frozen = metric == FROZEN;
        // More items than before always leave one that is new.
        let added =
            if frozen || after.len() > before.len() { minus(after, before, Item::identity) } else { Vec::new() };
        let removed = if frozen { minus(before, after, Item::identity) } else { Vec::new() };
        let beside = additions(base, head, metric);
        let (added, removed) = (both(added, beside.0), both(removed, beside.1));
        let worse = !(added.is_empty() && removed.is_empty());
        let (before, after) = (base.all(metric).len(), head.all(metric).len());
        let word = match (worse, allowed.contains(metric)) {
            (true, true) => "allowed by trailer",
            (true, false) => "FAIL",
            (false, _) if after < before => "improved",
            (false, _) => "ok",
        };
        report += &row(metric, before, after, word);
        ok &= !worse || allowed.contains(metric);
        let new = added.iter().map(|item| ("", item.text()));
        let all = new.chain(removed.iter().map(|item| ("removed ", item.text())));
        listed.extend(all.take(MAX_ITEMS).map(|(word, text)| (metric, word, cut(text), 1)));
        let rest = (added.len() + removed.len()).saturating_sub(MAX_ITEMS);
        if rest > 0 {
            listed.push((metric, "", format!("and {rest} more"), rest));
        }
        named.extend(added.into_iter().take(MAX_ITEMS).map(|item| (metric, item.clone())));
    }
    report += &row("logic_lines", base.logic_lines, head.logic_lines, "report only");
    let page = |text: fn(&str) -> String| {
        let mut page = report.clone();
        if !listed.is_empty() {
            page += "\nNew items:\n";
        }
        for (at, (metric, word, item, _)) in listed.iter().enumerate() {
            let line = format!("- `{metric}` {word}{}\n", text(item));
            if page.len() + line.len() > MAX_PAGE {
                let rest: usize = listed[at..].iter().map(|(.., count)| count).sum();
                _ = writeln!(page, "\nand {rest} more");
                break;
            }
            page += &line;
        }
        if !ok {
            page += "\nRemove the new items, or add a `Slopgate-Allow: <metric> <reason>` trailer to a commit.\n";
        }
        page
    };
    Verdict { report: page(str::to_owned), summary: page(quoted), ok, new: named }
}

/// The metrics that the `Slopgate-Allow` trailers of `span` allow, and whether a trailer had no reason.
fn allowed_by_trailers(root: &Path, span: &str) -> Result<(BTreeSet<String>, bool)> {
    let mut allowed = BTreeSet::new();
    let mut without_reason = false;
    for line in git(root, &["log", "--format=%(trailers:key=Slopgate-Allow,valueonly)", span, "--"])?.lines() {
        // The metrics come first, with a comma between them, then the reason.
        let (mut metrics, mut listing, mut reason) = (Vec::new(), true, false);
        let line = line.to_lowercase();
        let mut words = line.split_whitespace();
        while let Some(word) = words.next() {
            let names: Vec<&str> = word.split(',').filter(|name| !name.is_empty()).collect();
            if !listing || !names.iter().all(|name| GATED.contains(name)) {
                reason = VISIBLE.is_match(word) || words.any(|word| VISIBLE.is_match(word));
                break;
            }
            metrics.extend(names.into_iter().map(str::to_owned));
            listing = word.ends_with(',');
        }
        if reason {
            allowed.extend(metrics);
        } else {
            without_reason |= !metrics.is_empty();
        }
    }
    Ok((allowed, without_reason))
}

/// A checkout of one commit beside the repository; dropping it removes it.
struct Worktree<'a> {
    root: &'a Path,
    path: PathBuf,
}

impl<'a> Worktree<'a> {
    fn add(root: &'a Path, commit: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("slopgate-{}-{commit}", std::process::id()));
        git(root, &["worktree", "add", "--detach", &path.to_string_lossy(), commit])?;
        Ok(Self { root, path })
    }
}

impl Drop for Worktree<'_> {
    fn drop(&mut self) {
        _ = git(self.root, &["worktree", "remove", "--force", &self.path.to_string_lossy()]);
    }
}

/// Measure the base and the head with the same analysers: one that fails on either side is left out of both.
fn measure_both(root: &Path, base: &Path, mut tools: Tools) -> Result<(Measured, Measured, Vec<&'static str>)> {
    let mut left_out = Vec::new();
    // Each pass drops at least one of the analysers, so one pass has none left to fail.
    loop {
        let (before, after) = (measure(base, &tools)?, measure(root, &tools)?);
        let mut failed: Vec<&'static str> = before.failed_tools.iter().chain(&after.failed_tools).copied().collect();
        failed.sort_unstable();
        failed.dedup();
        if failed.is_empty() {
            return Ok((before, after, left_out));
        }
        // A pull request that an analyser cannot read may not fall back to the weaker matching by name.
        if let Some(tool) = after.failed_tools.iter().find(|tool| !before.failed_tools.contains(tool)) {
            return Err(format!(
                "`{tool}` ran on the base and fails on the pull request; make the code readable for it"
            )
            .into());
        }
        tools = tools.without(&failed);
        left_out.extend(failed);
    }
}

/// An error in one line, in which the runner finds no command. git repeats names and texts of the pull request in it.
#[must_use]
pub fn one_line(error: &str) -> String {
    harmless(&printable(error))
}

/// The runner reads a command of the old form anywhere in a line.
fn harmless(text: &str) -> String {
    text.replace("##[", "# #[")
}

/// A workflow command may not carry these characters as they are.
fn escaped(text: &str, property: bool) -> String {
    let text = harmless(text).replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A");
    if property { text.replace(':', "%3A").replace(',', "%2C") } else { text }
}

/// Gate a pull request against its base; on a push only report. Returns the exit code.
///
/// # Errors
/// When git fails or the step summary cannot be written.
pub fn ci(root: &Path) -> Result<u8> {
    let env = |key| std::env::var(key).unwrap_or_default();
    let (mut base_sha, event) = (env("SLOPGATE_BASE"), env("GITHUB_EVENT_NAME"));
    if base_sha.is_empty() && matches!(event.as_str(), "pull_request" | "merge_group") {
        eprintln!("slopgate: the {event} event gave no base commit, so there is nothing to compare with");
        return Ok(2);
    }
    let mut notes = Vec::new();
    let verdict = if base_sha.is_empty() {
        let head = measure(root, &Tools::from_env())?;
        compare(&head, &head, &BTreeSet::new(), &GATED)
    } else {
        // On the merge commit of a pull request the payload base can be stale; the first parent is the real base.
        let parents = git(root, &["rev-list", "--parents", "-n1", "HEAD", "--"])?;
        let mut span = format!("{base_sha}..HEAD");
        if let [_, first, second] = parents.split_whitespace().collect::<Vec<_>>().as_slice() {
            span = format!("{first}..{second}");
            (*first).clone_into(&mut base_sha);
        }
        if git(root, &["cat-file", "-e", &format!("{base_sha}^{{commit}}")]).is_err() {
            eprintln!("slopgate: base commit {base_sha} is missing; fetch-depth: 0 is needed");
            return Ok(2);
        }
        let worktree = Worktree::add(root, &base_sha)?;
        let (mut base, mut head, left_out) = measure_both(root, &worktree.path, Tools::from_env())?;
        base.follow(&renames(root, &base_sha, "HEAD"));
        env("GITHUB_ACTION_PATH").trim_end_matches('/').clone_into(&mut head.folder);
        for tool in left_out {
            notes.push(format!("Note: `{tool}` could not run, so its language was matched by name."));
        }
        let (allowed, without_reason) = allowed_by_trailers(root, &span)?;
        if without_reason {
            notes.push("Note: a `Slopgate-Allow` trailer without a reason was ignored.".to_owned());
        }
        compare(&base, &head, &allowed, &GATED)
    };
    let notes = notes.join("\n");
    println!("{}", harmless(&[verdict.report.as_str(), &notes].join("\n")));
    if env("GITHUB_ACTIONS") == "true" {
        for (metric, item) in verdict.new.iter().filter(|(_, item)| item.line > 0).take(MAX_ANNOTATIONS) {
            let (file, text) =
                (escaped(&item.file, true), escaped(&format!("new {metric}: {}", cut(item.text())), false));
            println!("::warning file={file},line={},title=slopgate::{text}", item.line);
        }
    }
    let summary = env("GITHUB_STEP_SUMMARY");
    if !summary.is_empty() {
        let mut out = std::fs::OpenOptions::new().append(true).create(true).open(summary)?;
        write!(out, "## slopgate\n\n{}\n{notes}", verdict.summary)?;
    }
    Ok(u8::from(!verdict.ok))
}

/// Print, for each of the last `count` first-parent commits, the metrics that it made worse and better.
///
/// # Errors
/// When git fails.
pub fn replay(clone: &Path, count: usize) -> Result<u8> {
    let log = git(clone, &["log", "--first-parent", &format!("-{}", count + 1), "--format=%H%x09%an%x09%s"])?;
    let worktree = Worktree::add(clone, "HEAD")?;
    let mut before: Option<Measured> = None;
    for line in log.lines().rev() {
        let [sha, author, subject] = line.splitn(3, '\t').collect::<Vec<_>>()[..] else { continue };
        git(&worktree.path, &["checkout", "--quiet", "--detach", sha, "--"])?;
        let after = measure(&worktree.path, &Tools::default())?;
        if let Some(before) = &mut before {
            before.follow(&renames(clone, &format!("{sha}^"), sha));
            let change = |metric: &&str| after.all(metric).len().cast_signed() - before.all(metric).len().cast_signed();
            let moved = |worse: bool| -> serde_json::Map<String, serde_json::Value> {
                let metrics = GATED.iter().filter(|metric| {
                    let stops = || !compare(before, &after, &BTreeSet::new(), &[**metric]).ok;
                    if worse { stops() } else { change(metric) < 0 && !stops() }
                });
                metrics.map(|metric| ((*metric).to_owned(), change(metric).into())).collect()
            };
            let logic = after.logic_lines.cast_signed() - before.logic_lines.cast_signed();
            let row = serde_json::json!({
                "author": author, "subject": subject, "worse": moved(true), "better": moved(false), "logic_lines": logic,
            });
            println!("{row}");
        }
        before = Some(after);
    }
    Ok(0)
}
