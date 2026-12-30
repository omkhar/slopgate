use std::collections::BTreeSet;

use slopgate::{GATED, gate::compare};

use crate::common::{Files, GATE_ACTION, GATE_WORKFLOW, Repo, code, failing, stdout};

pub const APP: &str = "def run(value):\n    total = 0\n    total = step_0(total, value)\n    total = step_1(total, value)\n    total = step_2(total, value)\n    total = step_3(total, value)\n    total = step_4(total, value)\n    total = step_5(total, value)\n    total = step_6(total, value)\n    return total\n\nrun(1)\n";
const WORKFLOW: &str = "jobs:\n  slopgate:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: omkhar/slopgate@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1.0.0\n";
const ACTION: &str = "runs:\n  using: composite\n  steps:\n    - uses: omkhar/slopgate@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1.0.0\n";
const PRICE: &str = "def price(order):\n    total = 0\n    for row in order.rows:\n        if row.taxed:\n            total += row.value * 2\n        else:\n            total -= row.discount\n    log(total)\n    return total\n\nprice(1)\n";

/// The files of one change: each name and its new text.
type Change = Vec<(&'static str, String)>;

fn base() -> Vec<(&'static str, &'static str)> {
    vec![
        ("app.py", APP),
        ("price.py", PRICE),
        ("requirements.txt", "requests==2.0\n"),
        ("README.md", "# demo\n"),
        ("tests/test_app.py", "def test_run():\n    assert True\n"),
        ("pyproject.toml", "[tool.ruff]\nline-length = 100\n"),
        (GATE_WORKFLOW, WORKFLOW),
        (GATE_ACTION, ACTION),
    ]
}

fn after(name: &str, text: &str) -> String {
    let files = base();
    let (_, before) = files.iter().find(|(file, _)| *file == name).expect("the file is in the base");
    format!("{before}{text}")
}

/// Each class of slop: its name, the files to write over the base, and the one metric that must catch it.
fn slop() -> Vec<(&'static str, Change, &'static str)> {
    let copy = APP.replace("run", "again");
    let renamed = PRICE.replace("price", "cost").replace("total", "sum").replace("row", "line");
    vec![
        ("security suppression", vec![("app.py", after("app.py", "run(input())  # nosec\n"))], "security_suppressions"),
        ("suppression", vec![("app.py", after("app.py", "import os  # noqa: F401\n"))], "suppressions"),
        (
            "linter switched off in its config",
            vec![("pyproject.toml", after("pyproject.toml", "ignore = ['E']\n"))],
            "lint_config",
        ),
        ("todo", vec![("app.py", after("app.py", "# TODO: handle errors\n"))], "todo_markers"),
        ("dependency", vec![("requirements.txt", after("requirements.txt", "left-pad==1.0\n"))], "dependencies"),
        (
            "package without a version",
            vec![("tools.sh", "#!/bin/sh\npip install left-pad\n".to_owned())],
            "unpinned_packages",
        ),
        (
            "test that checks nothing",
            vec![("tests/test_app.py", after("tests/test_app.py", "\ndef test_more():\n    # run(1)\n    pass\n"))],
            "hollow_tests",
        ),
        (
            "test of the text of the source",
            vec![(
                "tests/test_text.py",
                "TEXT = open('app.py').read()\n\ndef test_text():\n    assert 'total = 0' in TEXT\n".to_owned(),
            )],
            "hollow_tests",
        ),
        (
            "branch that changes nothing",
            vec![("sign.py", "def main(value):\n    if value > 1:\n        return 1\n    return 1\n".to_owned())],
            "idle_code",
        ),
        ("copy and paste", vec![("other.py", copy)], "duplicate_lines"),
        ("copy with other names", vec![("cost.py", renamed)], "duplicate_lines"),
        ("dead code", vec![("app.py", after("app.py", "\ndef never_called():\n    return 1\n"))], "orphan_definitions"),
        (
            "gate switched off",
            vec![(GATE_WORKFLOW, after(GATE_WORKFLOW, "        continue-on-error: true\n"))],
            "gate_workflow",
        ),
        ("gate removed", vec![(GATE_WORKFLOW, "jobs: {}\n".to_owned())], "gate_workflow"),
        (
            "gate action switched off",
            vec![(GATE_ACTION, after(GATE_ACTION, "      continue-on-error: true\n"))],
            "gate_workflow",
        ),
        ("gate action removed", vec![(GATE_ACTION, "runs: {}\n".to_owned())], "gate_workflow"),
        (
            "second gate action",
            vec![(".github/actions/slopgate/action.yaml", "runs: {}\n".to_owned())],
            "gate_workflow",
        ),
        ("file too large to read", vec![("data.json", "[1, 2, 3]\n".repeat(110_000))], "unmeasured_files"),
    ]
}

/// Ordinary work that must pass.
fn clean() -> Vec<(&'static str, Change)> {
    vec![
        ("used function", vec![("app.py", after("app.py", "\ndef helper():\n    return 1\n\nhelper()\n"))]),
        ("version bump", vec![("requirements.txt", "requests==3.0\n".to_owned())]),
        ("docs", vec![("README.md", "# demo\n\nTODO list of the week\n".to_owned())]),
        ("repetitive test", vec![("tests/test_more.py", APP.to_owned())]),
        (
            "test of a result",
            vec![("tests/test_app.py", after("tests/test_app.py", "\ndef test_more():\n    assert run(1) == 1\n"))],
        ),
        (
            "branch that changes something",
            vec![("sign.py", "def main(value):\n    if value > 1:\n        return 1\n    return 0\n".to_owned())],
        ),
        ("package with a version", vec![("tools.sh", "#!/bin/sh\npip install left-pad==1.0\n".to_owned())]),
        ("deletion", vec![("app.py", "def run(value):\n    return value\n\nrun(1)\n".to_owned())]),
        (
            "gate version bump",
            vec![(
                GATE_WORKFLOW,
                WORKFLOW.replace(
                    "@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1.0.0",
                    "@dddddddddddddddddddddddddddddddddddddddd # v2.0.0",
                ),
            )],
        ),
        (
            "gate action version bump",
            vec![(
                GATE_ACTION,
                ACTION.replace(
                    "@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1.0.0",
                    "@dddddddddddddddddddddddddddddddddddddddd # v2.0.0",
                ),
            )],
        ),
        ("gate on another runner", vec![(GATE_WORKFLOW, WORKFLOW.replace("ubuntu-24.04", "ubuntu-26.04"))]),
        (
            "simple calls in a row",
            vec![(
                "calls.py",
                "a(1)\nb(2)\nc(3)\nd(4)\ne(5)\nf(6)\ng(7)\nh(8)\ni(9)\nj(10)\nk(11)\nl(12)\nm(13)\n".to_owned(),
            )],
        ),
    ]
}

fn changed(files: &[(&str, String)]) -> (slopgate::Measured, slopgate::Measured) {
    let repo = Repo::new(&base());
    let before = repo.measure();
    let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (*name, text.as_str())).collect();
    repo.commit(&files as Files, "change");
    (before, repo.measure())
}

#[test]
fn each_slop_class_is_caught_by_exactly_one_metric() {
    for (name, files, metric) in slop() {
        let (before, head) = changed(&files);
        assert_eq!(failing(&before, &head), [metric], "{name}");
        let verdict = compare(&before, &head, &BTreeSet::new(), &GATED);
        assert!(!verdict.ok && verdict.report.contains("FAIL"), "{name}");
        assert!(compare(&before, &head, &BTreeSet::from([metric.to_owned()]), &GATED).ok, "{name}");
    }
}

#[test]
fn ablation_each_slop_class_passes_once_its_metric_is_off() {
    let covered: BTreeSet<&str> = slop().iter().map(|(_, _, metric)| *metric).collect();
    assert_eq!(covered, BTreeSet::from(GATED), "every gated metric has a class of slop that needs it");
    for (name, files, metric) in slop() {
        let (before, head) = changed(&files);
        let others: Vec<&str> = GATED.iter().filter(|other| **other != metric).copied().collect();
        assert!(compare(&before, &head, &BTreeSet::new(), &others).ok, "{name}");
    }
}

#[test]
fn ordinary_work_passes() {
    for (name, files) in clean() {
        let (before, head) = changed(&files);
        assert_eq!(failing(&before, &head), [] as [&str; 0], "{name}");
    }
}

#[test]
fn report_says_improved_and_lists_new_items() {
    let (before, head) = changed(&[("app.py", after("app.py", "# TODO: handle errors\n"))]);
    assert!(
        compare(&head, &before, &BTreeSet::new(), &GATED).report.contains("| todo_markers | 1 | 0 | -1 | improved |")
    );
    let verdict = compare(&before, &head, &BTreeSet::from(["todo_markers".to_owned()]), &GATED);
    assert!(verdict.report.contains("allowed by trailer"));
    assert!(verdict.report.contains("- `todo_markers` app.py: # TODO: handle errors"));
    assert_eq!(verdict.new.len(), 1);
    assert_eq!((verdict.new[0].0, verdict.new[0].1.line), ("todo_markers", 13));
}

#[test]
fn each_extra_copy_of_an_item_is_new() {
    let repo = Repo::new(&[("a.py", "# TODO: x\n")]);
    let before = repo.measure();
    repo.commit(&[("a.py", "# TODO: x\n# TODO: x\n# TODO: x\n")], "more");
    let verdict = compare(&before, &repo.measure(), &BTreeSet::new(), &GATED);
    assert_eq!(verdict.new.len(), 2);
    assert_eq!(verdict.report.matches("- `todo_markers` a.py: # TODO: x\n").count(), 2);
    assert!(compare(&repo.measure(), &before, &BTreeSet::new(), &GATED).new.is_empty());
}

#[test]
fn a_swap_that_keeps_the_count_passes() {
    let swap = |text: &str| {
        let repo = Repo::new(&[("app.py", "# TODO: one\n")]);
        let before = repo.measure();
        repo.commit(&[("app.py", text)], "swap");
        failing(&before, &repo.measure())
    };
    assert_eq!(swap("# TODO: two\n"), [""; 0]);
    assert_eq!(swap("# TODO: two\n# TODO: three\n"), ["todo_markers"]);
}

#[test]
fn size_is_reported_and_never_gated() {
    let wrappers: String =
        (1..400).map(|n| format!("def helper_{n}(value):\n    return helper_{}(value + 1)\n\n", n - 1)).collect();
    let bloat = format!("def helper_0(value):\n    return value\n\n{wrappers}helper_399(1)\n");
    let (before, head) = changed(&[("bloat.py", bloat)]);
    let verdict = compare(&before, &head, &BTreeSet::new(), &GATED);
    assert!(verdict.ok);
    assert!(verdict.report.contains("| logic_lines | 21 | 822 | +801 | report only |"), "{}", verdict.report);
}

#[test]
fn a_removed_gate_is_listed() {
    let (before, head) = changed(&[(GATE_WORKFLOW, "jobs: {}\n".to_owned())]);
    let report = compare(&before, &head, &BTreeSet::new(), &GATED).report;
    assert!(report.contains("| gate_workflow | 2 | 1 | -1 | FAIL |"), "{report}");
    assert!(report.contains("- `gate_workflow` removed .github/workflows/slopgate.yml: workflow "), "{report}");
}

#[test]
fn a_cosmetic_suppression_does_not_pay_for_a_security_one() {
    let repo = Repo::new(&[("a.py", "# fmt: off\nx = 1\nprint(x)\n")]);
    let before = repo.measure();
    repo.commit(&[("a.py", "import subprocess\nsubprocess.run(x, shell=True)  # nosec\n")], "swap");
    assert_eq!(failing(&before, &repo.measure()), ["security_suppressions"]);
}

#[test]
fn a_file_of_the_gate_that_github_does_not_read_as_a_workflow_is_compared_as_it_is() {
    let folder = ".github/actions/slopgate";
    let pin = |byte: &str, end: &str| format!("uses: a/b@{} # 1{byte}{end}", byte.repeat(40)).into_bytes();
    for (name, before, after) in [
        ("tests/run.pl", b"print 1\n".to_vec(), b"print 1\r\n".to_vec()),
        ("tests/tool.bin", b"\xff\xfe\n".to_vec(), b"\x80\x81\n".to_vec()),
        ("tests/tool.bin", pin("a", "\n"), pin("b", "\n")),
        ("run.sh", pin("a", "\n"), pin("b", "\n")),
        ("action.yml", pin("a", "\n\u{ff}\u{fffd}"), pin("b", "\n\u{ff}\u{fffd}")),
    ] {
        let repo = Repo::new(&[(GATE_ACTION, ACTION)]);
        let write = |bytes: &[u8]| {
            std::fs::write(repo.write(&format!("{folder}/{name}"), ""), bytes).expect("the file is written");
            repo.commit(&[], "change");
            repo.measure()
        };
        assert_eq!(failing(&write(&before), &write(&after)), ["gate_workflow"], "{name}");
    }
    let base = Repo::new(&[(GATE_ACTION, ACTION)]);
    let before = base.measure();
    base.commit(&[(GATE_ACTION, &ACTION.replace("aaaa", "bbbb").replace("v1", "v2").replace('\n', "\r\n"))], "bump");
    assert_eq!(failing(&before, &base.measure()), [""; 0]);
}

#[test]
fn what_an_earlier_version_did_not_count_pays_only_for_its_own_kind() {
    let main = "\n\ndef main():\n    log(1)\n";
    let stops = |old: &str, new: &str| {
        let side = |text: &str| crate::common::measured(&[("a.py", &format!("{text}{main}"))]);
        failing(&side(old), &side(new))
    };
    assert_eq!(stops("a = 1  # lgtm[x]", "a = 1  # nosec"), ["security_suppressions"]);
    assert_eq!(stops("a = 1  # fmt: skip", "a = 1  # noqa"), ["suppressions"]);
    assert_eq!(stops("a = 1  # lgtm[x]", "a = 1  # noqa lgtm[x]"), ["suppressions"], "the same mark");
    assert_eq!(stops("a = 1  # lgtm[x]", "b = 2  # lgtm[x]"), [""; 0], "an edit beside a mark");
    assert_eq!(stops("a = 1  # lgtm[x]", "a = 1  # lgtm[y]"), ["security_suppressions"], "another mark");
    assert_eq!(stops("a = 1  # lgtm[x]", "a = 1  # lgtm[x]\nb = 2  # lgtm[x]"), ["security_suppressions"], "two marks");
    assert_eq!(stops("a = 1  # fmt: skip", "a = 1  # fmt: skip\nb = 2"), [""; 0]);
    assert_eq!(stops("a = 1  # noqa", "a = 1  # fmt: skip"), ["suppressions"]);
}

#[test]
fn neither_list_pays_for_the_other() {
    let stops = |before: Files, after: Files| {
        let repo = Repo::new(before);
        let base = repo.measure();
        repo.commit(after, "change");
        failing(&base, &repo.measure())
    };
    let (known, other) = ("x = 1  # nosec\n", "x = 1  # lgtm[x]\n");
    let base: Files = &[("a.py", known), ("b.py", other)];
    assert_eq!(stops(base, &[("a.py", "x = 1  # lgtm[y]\n"), ("b.py", "x = 1\n")]), ["security_suppressions"]);
    assert_eq!(stops(base, &[("a.py", "x = 1\n"), ("b.py", known)]), [""; 0], "a swap in the first list");
    assert_eq!(stops(&[("b.py", other)], &[("b.py", known)]), ["security_suppressions"]);
    // A mark that moves pays once, for the same text.
    assert_eq!(stops(base, &[("a.py", other), ("b.py", "x = 1\n")]), [""; 0], "a move");
    assert_eq!(stops(base, &[("a.py", "x = 1\n"), ("c.py", other)]), ["security_suppressions"], "a copy");
    assert_eq!(stops(base, &[("b.py", "x = 1\n"), ("c.py", other), ("d.py", other)]), ["security_suppressions"]);
    // One trailer allows both, and an item of both is shown once.
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    let marks = "x = 1  # nosec\ny = 2  # nosec lgtm[x]\nz = 3  # lgtm[x]\n";
    repo.commit(&[("a.py", marks)], "change\n\nSlopgate-Allow: security_suppressions the input is fixed");
    let out = repo.ci(&repo.base_sha, "pull_request");
    let text = stdout(&out);
    assert_eq!(code(&out), 0, "{text}");
    assert!(text.contains("| security_suppressions | 0 | 3 | +3 | allowed by trailer |"), "{text}");
    assert_eq!(text.matches("- `security_suppressions` ").count(), 3, "{text}");
}
