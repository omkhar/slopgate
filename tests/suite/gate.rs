use std::collections::BTreeSet;

use slopgate::{GATED, gate::compare};

use crate::common::{Files, GATE_ACTION, GATE_WORKFLOW, Repo, failing};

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
fn size_is_reported_and_never_gated() {
    let wrappers: String =
        (1..400).map(|n| format!("def helper_{n}(value):\n    return helper_{}(value)\n\n", n - 1)).collect();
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
