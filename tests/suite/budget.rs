//! What the search beside the floor costs. Each sum is pinned to the unit, because a part that costs nothing is a part
//! that can make the gate slow.

use std::collections::{BTreeSet, HashMap};

use slopgate::{Item, Measured, Tools, gate, measure_within};

use crate::common::{Repo, keys};

const TOO_MUCH: &str = "the whole checkout: too much to read";

/// Whether the search ends within this work and memory.
fn ends(repo: &Repo, work: usize, kept: usize) -> bool {
    let found = measure_within(&repo.root, &Tools::default(), work, kept).expect("git works");
    !keys(&found, "unmeasured_files").iter().any(|key| key == TOO_MUCH)
}

/// The least amount that is enough.
fn least(is_enough: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, 1_000_000_000);
    while low < high {
        let middle = usize::midpoint(low, high);
        if is_enough(middle) { high = middle } else { low = middle + 1 }
    }
    low
}

/// The work and the memory that these files need.
fn price(files: &[(&str, &str)]) -> (usize, usize) {
    let repo = Repo::new(files);
    // Git writes the text of an `ident` file only when it checks it out.
    repo.git(&["rm", "-q", "-r", "--cached", "."]);
    repo.git(&["reset", "-q", "--hard"]);
    (least(|work| ends(&repo, work, usize::MAX)), least(|kept| ends(&repo, usize::MAX, kept)))
}

#[test]
fn a_plain_file_costs_its_bytes_and_its_lines() {
    let line = format!("x = \"{}\"\n", "a".repeat(300));
    assert_eq!(price(&[("a.py", "x = 1\n")]), (7_616, 0));
    assert_eq!(price(&[("a.py", &line), ("folder/b.py", &line.repeat(3))]), (187_752, 0));
}

#[test]
fn a_file_that_the_floor_does_not_read_costs_more() {
    assert_eq!(price(&[(".github/tests/a.bin", "x  # nosec\ny  # noqa\nz\n")]), (5_009_406, 566));
}

#[test]
fn both_texts_of_a_file_that_git_changes_cost() {
    let text = "a = 1  # nosec $Id$\nb = 2  # noqa\n# TODO c $Id$\n# TODO d\n";
    assert_eq!(price(&[(".gitattributes", "*.py ident\n"), ("a.py", text), ("b.py", "# TODO e\n")]), (41_500, 1_730));
}

#[test]
fn a_new_mark_a_link_and_a_hidden_module_cost() {
    let go = "package a\n\nimport \"example.com/b/c\"\n\nfunc F() { c.G() }\n";
    let module = "module example.com/a\n\nrequire example.com/b v1.0.0 // indirect\n";
    let marks = "x = 1  # lgtm[x]\ny = 2  # fmt: skip\n";
    assert_eq!(price(&[("go.mod", module), ("in/ner/a.go", go), ("m.py", marks)]), (32_410, 714));
    // Without an indirect module there is nothing to look up.
    let direct = module.replace(" // indirect", "");
    assert_eq!(price(&[("go.mod", &direct), ("in/ner/a.go", go), ("in/ner/b.go", "package a\n")]), (29_934, 124));
}

#[test]
fn a_line_that_other_readers_end_and_a_long_one_cost() {
    let ends = "x = 1\u{2028}y = 2  # lgtm[x]\nz = 3\n";
    assert_eq!(price(&[("a.py", ends)]), (13_668, 207));
    assert_eq!(price(&[("a.py", &format!("x = 1\ny = \"{}\"\n", "a".repeat(5000)))]), (5_245_328, 239));
    let open = "on: push\njobs:\n  test:\n    name: slop${{ inputs.x }}\n    steps:\n      - run: test\n";
    assert_eq!(price(&[(".github/workflows/a.yml", open)]), (13_276, 360));
    assert_eq!(price(&[("requirements.txt", "name @ https://example.com/name.zip\n")]), (9_926, 376));
}

#[test]
fn a_pin_costs() {
    let pin = format!("on: push\njobs:\n  a:\n    steps:\n      - uses: octo/tool@{} # v1\n", "a".repeat(40));
    assert_eq!(price(&[(".github/workflows/a.yml", &pin)]), (15_132, 364));
}

#[test]
fn a_test_costs_with_its_holder_and_its_helpers() {
    let text = "import app\n\n\ndef helper(x):\n    return app.run(x)\n\n\nclass TestA:\n    @mark(\n        1\n    )\n    \
                def test_a(self):\n        assert helper(1) == 2\n\n    def test_b(self):\n        assert True\n";
    assert_eq!(price(&[("tests/test_a.py", text)]), (72_786, 18_078));
}

#[test]
fn a_copy_between_tests_costs() {
    let block: String = (0..9).map(|n| format!("    name_{n} = make_{n}(first, second_{n}, third)\n")).collect();
    let (one, two) = (format!("def a():\n{block}"), format!("def b():\n{block}    other = 1\n"));
    let more = format!("def c():\n{}", block.replace("first", "zero"));
    assert_eq!(price(&[("tests/one.py", &one), ("tests/two.py", &two), ("tests/more.py", &more)]), (535_005, 10_790));
}

#[test]
fn a_file_that_nothing_else_reads_can_end_the_budget() {
    let repo = Repo::new(&[(".github/tests/a.bin", "x\n")]);
    assert!(!ends(&repo, 0, usize::MAX));
    assert!(ends(&repo, usize::MAX, usize::MAX));
}

#[test]
fn a_report_fills_its_page_to_the_last_byte() {
    let of = |last: usize| {
        let item = |n: usize| {
            let text = "a".repeat(if n == 0 { last } else { 990 });
            Item { key: format!("{n:04} {text}"), shown: None, file: "a.py".to_owned(), line: 1, is_old: true }
        };
        let mut head = Measured::default();
        head.items.insert("todo_markers", (0..987).map(item).collect());
        gate::compare(&Measured::default(), &head, &BTreeSet::new(), &["todo_markers"]).report
    };
    let advice = "\nRemove the new items";
    let page = |last: usize| of(last).find(advice).expect("the advice is there");
    assert!(page(1) < 1_000_000);
    let room = 1_000_000 - page(1) + 1;
    assert!(!of(room).contains(" more\n"), "{room}");
    assert_eq!(page(room), 1_000_000);
    assert!(of(room + 1).contains("\nand 1 more\n"));
}

#[test]
fn a_report_without_new_items_has_no_list() {
    let none = Measured::default();
    assert!(!gate::compare(&none, &none, &BTreeSet::new(), &["todo_markers"]).report.contains("New items"));
}

#[test]
fn a_base_that_ends_the_budget_shows_no_pin_that_stayed() {
    let of = |byte: &str| format!("on: push\njobs:\n  a:\n    steps:\n      - uses: b/a@{} # v1.0\n", byte.repeat(40));
    let repo = Repo::new(&[("a.py", "x = 1\n"), (".github/workflows/z.yml", &of("a"))]);
    let base = measure_within(&repo.root, &Tools::default(), 1, usize::MAX).expect("git works");
    let head = Repo::new(&[(".github/workflows/z.yml", &of("b"))]).measure();
    let asked = gate::compare(&base, &head, &BTreeSet::new(), &["dependencies"]);
    assert_eq!(asked.new.len(), 1);
}

#[test]
fn a_change_of_a_base_that_ends_the_budget_can_hide_a_gate_that_went() {
    let failing = |base: &Measured, head: &Measured, allowed: &[&str]| {
        let allowed: BTreeSet<String> = allowed.iter().map(|&metric| metric.to_owned()).collect();
        let verdict = gate::compare(base, head, &allowed, &["gate_workflow", "unmeasured_files"]);
        (verdict.ok, verdict.report.contains(&format!("`gate_workflow` removed {TOO_MUCH}")))
    };
    let gate = "runs:\n  steps:\n    - run: \"slopg\\x61te ci\"\n";
    let repo = Repo::new(&[(".github/actions/x/action.yml", gate), ("a.py", "x = 1\n")]);
    let read = |kept: usize| measure_within(&repo.root, &Tools::default(), usize::MAX, kept).expect("git works");
    let (cut, whole, mut renamed) = (read(0), read(usize::MAX), read(0));
    renamed.follow(&HashMap::from([("the whole checkout".to_owned(), "a.txt".to_owned())]));
    assert!(failing(&cut, &cut, &[]).0, "nothing changes");
    repo.git(&["rm", "-q", "-r", ".github"]);
    let head = read(usize::MAX);
    assert_eq!(failing(&whole, &head, &[]), (false, false), "the whole base names the gate");
    assert_eq!(failing(&cut, &head, &[]), (false, true));
    assert!(failing(&cut, &head, &["gate_workflow"]).0);
    // A file with the name of this item can be renamed.
    assert_eq!(failing(&renamed, &head, &[]), (false, true));
    // The decision about the size says nothing about the gate.
    repo.write(".github/tests/a.bin", "x\n");
    repo.git(&["add", "-A"]);
    assert_eq!(failing(&cut, &read(0), &["unmeasured_files"]), (false, true));
    // A line that nobody could read says nothing about the gate when it goes, also from such a base.
    for name in ["b.py", "c.py"] {
        repo.write(name, &"x".repeat(5000));
    }
    repo.git(&["add", "-A"]);
    let both = (0..100).map(|step| read(step * 10)).find(|side| keys(side, "unmeasured_files").len() == 2);
    let both = both.expect("the budget ends after the line");
    let report = gate::compare(&both, &head, &BTreeSet::new(), &["gate_workflow"]).report;
    assert!(report.contains(&format!("removed {TOO_MUCH}")) && !report.contains(".py"), "{report}");
    // A checkout that is too much to read now does not say that anything went.
    assert_eq!(failing(&head, &read(0), &["unmeasured_files"]), (true, false));
}
