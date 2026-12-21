//! Compare two measurements, and gate a pull request in GitHub Actions.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::{GATED, Item, Measured, Result, Tools, git, measure};

/// A change to this metric fails in either direction: the gate may not be edited without a reason.
const FROZEN: &str = "gate_workflow";
const MAX_ANNOTATIONS: usize = 10;

/// What `compare` decided.
pub struct Verdict {
    /// The table and the new items, as markdown.
    pub report: String,
    /// Whether the change may merge.
    pub ok: bool,
    /// The new items of each metric that got worse.
    pub new: Vec<(&'static str, Item)>,
}

/// The items of `ours` that `theirs` does not have, counting copies.
fn minus<'a>(ours: &'a [Item], theirs: &[Item]) -> Vec<&'a Item> {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for item in theirs {
        *left.entry(&item.key).or_default() += 1;
    }
    let unmatched = |item: &&Item| match left.get_mut(item.key.as_str()) {
        Some(count) if *count > 0 => {
            *count -= 1;
            false
        }
        _ => true,
    };
    ours.iter().filter(unmatched).collect()
}

/// Decide whether `head` may replace `base`. A metric in `allowed` may get worse.
#[must_use]
pub fn compare(base: &Measured, head: &Measured, allowed: &BTreeSet<String>, gated: &[&'static str]) -> Verdict {
    let mut report = "| metric | base | head | change | verdict |\n| --- | --- | --- | --- | --- |\n".to_owned();
    let mut listed = String::new();
    let mut verdict = Verdict { report: String::new(), ok: true, new: Vec::new() };
    let row = |metric: &str, before: usize, after: usize, word: &str| {
        format!("| {metric} | {before} | {after} | {:+} | {word} |\n", after.cast_signed() - before.cast_signed())
    };
    for &metric in gated {
        let (before, after) = (base.of(metric), head.of(metric));
        let added = minus(after, before);
        let removed = if metric == FROZEN { minus(before, after) } else { Vec::new() };
        let worse = after.len() > before.len() || (metric == FROZEN && !(added.is_empty() && removed.is_empty()));
        let word = match (worse, allowed.contains(metric)) {
            (true, true) => "allowed by trailer",
            (true, false) => "FAIL",
            (false, _) if after.len() < before.len() => "improved",
            (false, _) => "ok",
        };
        report += &row(metric, before.len(), after.len(), word);
        if worse {
            verdict.ok &= allowed.contains(metric);
            for item in &added {
                _ = writeln!(listed, "- `{metric}` {}", item.key);
            }
            for item in &removed {
                _ = writeln!(listed, "- `{metric}` removed {}", item.key);
            }
            verdict.new.extend(added.into_iter().map(|item| (metric, item.clone())));
        }
    }
    report += &row("logic_lines", base.logic_lines, head.logic_lines, "report only");
    if !listed.is_empty() {
        report += "\nNew items:\n";
        report += &listed;
    }
    if !verdict.ok {
        report += "\nRemove the new items, or add a `Slopgate-Allow: <metric> <reason>` trailer to a commit.\n";
    }
    verdict.report = report;
    verdict
}

/// The metrics that the `Slopgate-Allow` trailers of `span` allow, and whether a trailer had no reason.
fn allowed_by_trailers(root: &Path, span: &str) -> Result<(BTreeSet<String>, bool)> {
    let mut allowed = BTreeSet::new();
    let mut without_reason = false;
    for line in git(root, &["log", "--format=%(trailers:key=Slopgate-Allow,valueonly)", span])?.lines() {
        // The metrics come first, with a comma between them, then the reason.
        let (mut metrics, mut listing, mut reason) = (Vec::new(), true, false);
        for word in line.to_lowercase().split_whitespace() {
            let names: Vec<&str> = word.split(',').filter(|name| !name.is_empty()).collect();
            if !listing || !names.iter().all(|name| GATED.contains(name)) {
                reason = true;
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
    // Each pass drops at least one of the two analysers, so the third pass has none left to fail.
    for _ in 0..3 {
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
    Err(format!("the analysers {left_out:?} still fail after they were left out").into())
}

/// A workflow command may not carry these characters as they are.
fn escaped(text: &str, property: bool) -> String {
    let text = text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A");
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
        let parents = git(root, &["rev-list", "--parents", "-n1", "HEAD"])?;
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
        let (base, head, left_out) = measure_both(root, &worktree.path, Tools::from_env())?;
        for tool in left_out {
            notes.push(format!("Note: `{tool}` could not run, so its language was matched by name."));
        }
        let (allowed, without_reason) = allowed_by_trailers(root, &span)?;
        if without_reason {
            notes.push("Note: a `Slopgate-Allow` trailer without a reason was ignored.".to_owned());
        }
        compare(&base, &head, &allowed, &GATED)
    };
    let report = [verdict.report.as_str(), &notes.join("\n")].join("\n");
    println!("{report}");
    if env("GITHUB_ACTIONS") == "true" {
        for (metric, item) in verdict.new.iter().filter(|(_, item)| item.line > 0).take(MAX_ANNOTATIONS) {
            let (file, text) = (escaped(&item.file, true), escaped(&format!("new {metric}: {}", item.key), false));
            println!("::warning file={file},line={},title=slopgate::{text}", item.line);
        }
    }
    let summary = env("GITHUB_STEP_SUMMARY");
    if !summary.is_empty() {
        let mut out = std::fs::OpenOptions::new().append(true).create(true).open(summary)?;
        write!(out, "## slopgate\n\n{report}")?;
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
        git(&worktree.path, &["checkout", "--quiet", "--detach", sha])?;
        let after = measure(&worktree.path, &Tools::default())?;
        if let Some(before) = &before {
            let change = |metric: &&str| after.of(metric).len().cast_signed() - before.of(metric).len().cast_signed();
            let moved = |worse: bool| -> serde_json::Map<String, serde_json::Value> {
                let metrics = GATED.iter().filter(|metric| if worse { change(metric) > 0 } else { change(metric) < 0 });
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
