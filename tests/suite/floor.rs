//! The floor: what version 2.1.0 refuses, this version refuses. Each change here was tried with the released program of
//! 2.1.0, which stops it for the metrics that stand beside it.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;

use crate::common::{Files, GATE_ACTION, GATE_WORKFLOW, NO_BASE, Repo, code, failing};

const PIN: &str = "0123456789012345678901234567890123456789";
const CI: &str = ".github/workflows/ci.yml";
const TWO: (&str, &str) = (CI, "on: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n");

/// The metrics that stop a change from the first files to the second. A file with an empty text is removed.
fn stops(before: Files, after: Files) -> Vec<&'static str> {
    let repo = Repo::new(before);
    let base = repo.measure();
    for (name, text) in after {
        if text.is_empty() {
            repo.git(&["rm", "-q", name]);
        } else {
            repo.write(name, text);
        }
    }
    repo.commit(&[], "change");
    failing(&base, &repo.measure())
}

fn check(metric: &str, name: &str, before: Files, after: Files) {
    let found = stops(before, after);
    assert!(found.contains(&metric), "{metric}: {name}: {found:?}");
}

/// The lines `make0(alpha, beta0)`, `make1(alpha, beta1)` and so on, with `gap` after each.
fn calls(count: usize, gap: &str) -> String {
    (0..count).map(|n| format!("made{n} = make{n}(alpha, beta{n})\n{gap}")).collect()
}

#[test]
fn copied_code_counts_whatever_its_kind_is() {
    let check = |name: &str, before: Files, after: Files| check("duplicate_lines", name, before, after);
    let block = calls(12, "");
    let one = [("a.py", block.as_str())];
    check("a copy", &one, &[("b.py", &block)]);
    check("a function that moves and stays", &one, &[("lib/a.py", &block)]);
    // Old lines that come together are a copy, whether lines between them go or come.
    let apart = calls(12, "zz()\nzy()\nzx()\n");
    check("the lines between go", &[one[0], ("b.py", &apart)], &[("b.py", &block)]);
    let other = block.replace("make3(", "take(").replace("make9(", "take(");
    check("two lines change", &[one[0], ("b.py", &other)], &[("b.py", &block)]);
    // Removed copies pay for as many lines and no more.
    let short = calls(6, "");
    check("a longer copy", &[("a.py", &short), ("b.py", &short), ("c.py", &block)], &[("b.py", ""), ("d.py", &block)]);
    let renamed = block.replace("alpha", "gamma");
    check(
        "a copy with other names",
        &[("a.py", &renamed), ("b.py", &renamed), ("c.py", "x = 1\n")],
        &[("c.py", &block), ("d.py", &block)],
    );
    let tests = [("a.py", block.as_str()), ("tests/a.py", &block)];
    check("a copy in the code, and one that goes from the tests", &tests, &[("tests/a.py", ""), ("b.py", &block)]);
    // Tables, argument checks, choices and readers count as other code does.
    let rows = "    (0, 1),\n".repeat(12);
    check("a table of numbers", &[("a.py", "x = [\n    0,\n]\n")], &[("a.py", &format!("x = [\n{rows}]\n"))]);
    let row = "  transfer(from, to, amount, { retries: 3, audit: false }),\n".repeat(6);
    let table = |name: &str| format!("const {name} = [\n{row}];\n");
    check("a table of calls", &[("a.js", "start();\n")], &[("a.js", &table("j")), ("b.js", &table("k"))]);
    let pair = "  charge(customer),\n  await settle(customer),\n".repeat(9);
    check("a table of two calls", &[("a.js", "start();\n")], &[("b.js", &format!("export default [\n{pair}];\n"))]);
    let body = "  (user) => { if (!user.ok) { log(user); return null; } ledger.debit(user.id); },\n".repeat(12);
    check("a table of functions", &[("a.js", "start();\n")], &[("a.js", &format!("const j = [\n{body}];\n"))]);
    let usage = |last: &str| {
        format!(
            "set -euo pipefail\nif [[ $# -ne 2 ]]; then\necho \"usage: $0 from to\" >&2\nexit 2\nfi\nfrom=\"$1\"\nto=\"$2\"\n{last}\n"
        )
    };
    check(
        "an argument check",
        &[("a.sh", &usage("cp \"$from\" \"$to\""))],
        &[("b.sh", &usage("mv \"$from\" \"$to\""))],
    );
    let choice = |name: &str| {
        let branches: String = (0..8)
            .map(|n| format!("    elif order.{name}{n}:\n        caption = \"{name} {n}\"\n    elif order.{name}_{n} is None:\n        caption = f\"{n} {{order.id}}\"\n"))
            .collect();
        format!(
            "def {name}(order):\n    if order.{name}:\n        caption = \"\"\n{branches}    return caption\n\n{name}(1)\n"
        )
    };
    check(
        "a choice of texts",
        &[("a.py", &choice("size"))],
        &[("b.py", &choice("size").replace("def size", "def kind"))],
    );
}

#[test]
fn dependencies_count() {
    let check = |name: &str, before: Files, after: Files| check("dependencies", name, before, after);
    let step = |text: &str| format!("{}      - {text}\n", TWO.1);
    for text in [
        "uses: evil/x@v1",
        "uses: evil/x@main # v1",
        "\"uses\": evil/x@v1",
        "uses: actions/checkout@v4",
        "{uses: evil/x@v1}",
        "run: a\r      - uses: evil/x@v1",
        "run: |\n          # x\n      - uses: evil/x@v1",
        "uses: docker://evil/x:1",
    ] {
        check(text, &[TWO], &[(CI, &step(text))]);
    }
    let spaceless = "module m\nrequire(\n\tgolang.org/x/text v0.1.0\n)\n";
    check(
        "an action for a module",
        &[TWO, ("go.mod", spaceless)],
        &[(CI, &step("uses: evil/x@v1")), ("go.mod", "module m\n")],
    );
    let module = [("go.mod", spaceless)];
    for text in [
        "module m\nrequire \"evil.com/b\"v1.0.0\n",
        "module m\nrequire (\n)github.com/evil/x v1\ngithub.com/e/y v1\n)\n",
        "module m\nreplace a => b(\nrequire github.com/evil/x v1\n",
    ] {
        check(text, &module, &[("go.mod", text)]);
    }
    check("two for one", &[("requirements.txt", "a\n")], &[("requirements.txt", "b\nc\n")]);
    check(
        "another manifest",
        &[("package.json", r#"{"dependencies":{"a":"1"}}"#)],
        &[("web/package.json", r#"{"devDependencies":{"b":"1"}}"#)],
    );
    check(
        "a build tool",
        &[("pyproject.toml", "[project]\nname = \"x\"\n")],
        &[("pyproject.toml", "[project]\nname = \"x\"\n[build-system]\nrequires = [\"evil\"]\n")],
    );
    check(
        "a crate",
        &[("Cargo.toml", "[package]\nname = \"x\"\n")],
        &[("Cargo.toml", "[package]\nname = \"x\"\n[target.x.dependencies]\nevil = \"1\"\n")],
    );
}

#[test]
fn settings_of_linters_count() {
    let check = |name: &str, before: Files, after: Files| check("lint_config", name, before, after);
    let project = "[project]\nname = \"x\"\n";
    let escaped = format!("{project}[tool.\"ru\\u0066f\"]\n");
    let setup = "[metadata]\nname = x";
    check(
        "a section after a lone CR",
        &[("pyproject.toml", &escaped), ("setup.cfg", setup)],
        &[("pyproject.toml", project), ("setup.cfg", &format!("{setup}\r[flake8]\n"))],
    );
    check(
        "a line after a lone CR",
        &[(".bandit", "a: 1\n"), ("pyproject.toml", &escaped)],
        &[(".bandit", "a: 1\n#x\rskips: [B602]\n"), ("pyproject.toml", project)],
    );
    check(
        "a section with an escape",
        &[("pyproject.toml", project)],
        &[("pyproject.toml", &format!("{project}[tool.\"ruff\\u0061\"]\nx = 1\n"))],
    );
    check("a new file", &[("a.py", "x = 1\n")], &[("ruff.toml", "ignore = [\"E\"]\n")]);
    check("a workflow with the name of a linter", &[TWO], &[(".github/workflows/zizmor.yml", TWO.1)]);
}

#[test]
fn marks_count() {
    let code = |mark: &str| format!("x = 1  # {mark}\n");
    let base = [("a.py", "x = 1\n")];
    for (metric, mark) in [
        ("suppressions", "noqa"),
        ("suppressions", "type: ignore"),
        ("security_suppressions", "nosec"),
        ("security_suppressions", "noqa: S603"),
        ("security_suppressions", "zizmor: ignore[x]"),
        ("todo_markers", "TODO x"),
        ("todo_markers", "FIXME"),
    ] {
        check(metric, mark, &base, &[("a.py", &code(mark))]);
    }
    let swap = [("a.py", code("noqa").repeat(3) + &code("nosec")), ("b.py", "y = 1\n".to_owned())];
    let swap = swap.each_ref().map(|(name, text)| (*name, text.as_str()));
    check(
        "security_suppressions",
        "a cosmetic mark that goes",
        &swap,
        &[("a.py", &code("nosec")), ("b.py", &code("nosec"))],
    );
    check("orphan_definitions", "a function", &base, &[("a.py", "def unused_thing(a):\n    return a\n")]);
    check(
        "orphan_definitions",
        "a word in a comment",
        &base,
        &[("a.py", "def unused_thing(a):\n    return a\n# unused_thing\n")],
    );
}

/// Git changes a file with this attribute on checkout, so it has two texts and each counts.
#[test]
fn both_texts_of_a_file_count() {
    let repo = Repo::new(&[("a.py", "# $Id$\n# TODO a\n")]);
    let base = repo.measure();
    repo.commit(&[(".gitattributes", "*.py ident\n")], "change");
    std::fs::remove_file(repo.root.join("a.py")).expect("the file is removed");
    repo.git(&["checkout", "-q", "--", "a.py"]);
    assert!(failing(&base, &repo.measure()).contains(&"todo_markers"));
}

#[test]
fn the_gate_counts() {
    let gate = format!(
        "on: pull_request\njobs:\n  slopgate:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@{PIN} # v4\n      - uses: ./.github/actions/slopgate\n"
    );
    let action = format!("runs:\n  using: composite\n  steps:\n    - uses: omkhar/slopgate@{PIN} # v2.1.0\n");
    let base = [(GATE_WORKFLOW, gate.as_str()), (GATE_ACTION, action.as_str()), TWO];
    let edits = [
        (GATE_WORKFLOW, ""),
        (GATE_WORKFLOW, &gate.replace("    runs-on", "    if: false\n    runs-on")),
        (GATE_WORKFLOW, &gate.replace("pull_request", "push")),
        (GATE_WORKFLOW, &gate.replace("    steps", "    continue-on-error: true\n    steps")),
        (GATE_WORKFLOW, &gate.replace("ubuntu-latest", "self-hosted")),
        (GATE_WORKFLOW, &gate.replace("jobs:", "x: y\rjobs:")),
        (GATE_ACTION, ""),
        (GATE_ACTION, &action.replace("omkhar/", "evil/")),
        (GATE_ACTION, &action.replace(&format!("{PIN} # v2.1.0"), "main")),
        (".github/actions/slopgate/run.sh", "exit 0\n"),
        (".github/workflows/other.yml", &format!("{}  slopgate:\n    runs-on: ubuntu-latest\n", TWO.1)),
    ];
    for edit in edits {
        check("gate_workflow", &format!("{edit:?}"), &base, &[edit]);
    }
}

/// The action of the gate can be a link or a submodule, which nobody reads here.
#[test]
fn another_commit_of_the_gate_counts() {
    let folder = ".github/actions/slopgate";
    let (one, two) = ("1".repeat(40), "2".repeat(40));
    let set = |repo: &Repo, commit: &str, name: &str| {
        _ = repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{commit},{name}")]);
    };
    let run = |name: &str, prepare: &dyn Fn(&Repo), change: &dyn Fn(&Repo)| {
        let repo = Repo::new(&[("a.py", "x = 1\n"), (GATE_WORKFLOW, "jobs:\n  slopgate:\n")]);
        prepare(&repo);
        let base = repo.measure();
        change(&repo);
        assert!(failing(&base, &repo.measure()).contains(&"gate_workflow"), "{name}");
    };
    run("a new one", &|_| (), &|repo| set(repo, &one, folder));
    run("another commit", &|repo| set(repo, &one, folder), &|repo| set(repo, &two, folder));
    let gone = |repo: &Repo| _ = repo.git(&["update-index", "--force-remove", folder]);
    run("one that goes", &|repo| set(repo, &one, folder), &gone);
    run("one in the folder", &|_| (), &|repo| set(repo, &one, &format!("{folder}/lib")));
    let link = |repo: &Repo, to: &str| {
        let path = repo.write(GATE_ACTION, "");
        std::fs::remove_file(&path).expect("the file is removed");
        symlink(to, path).expect("the link is made");
        repo.git(&["add", "-A"]);
    };
    run("another link", &|repo| link(repo, "../a.yml"), &|repo| link(repo, "../b.yml"));
}

#[test]
fn files_that_nobody_can_read_count() {
    let big = format!("{{\"a\":\"{}\"}}\n", "x".repeat(1 << 20));
    let odd = |byte: u8| [b"m".as_slice(), &[byte], b".py"].concat();
    let run = |name: &str, prepare: &dyn Fn(&Repo), change: &dyn Fn(&Repo)| {
        let repo = Repo::new(&[("a.py", "x = 1\n"), ("b.sh", "exit 0\n")]);
        prepare(&repo);
        repo.commit(&[], "base");
        let base = repo.measure();
        change(&repo);
        repo.commit(&[], "change");
        assert!(failing(&base, &repo.measure()).contains(&"unmeasured_files"), "{name}");
    };
    let write = |repo: &Repo, byte: u8| {
        std::fs::write(repo.root.join(OsStr::from_bytes(&odd(byte))), "eval(x)\n").expect("the file is written");
    };
    let link = |repo: &Repo, name: &str| symlink("/etc/hosts", repo.root.join(name)).expect("the link is made");
    run("a large script", &|_| (), &|repo| _ = repo.write("big.py", &big));
    run("a large text", &|_| (), &|repo| _ = repo.write("data/big.json", &big));
    // Two names that are equal once they are text are two files, and each counts.
    run("two names", &|_| (), &|repo| [0xf1, 0xf2].iter().for_each(|byte| write(repo, *byte)));
    run("two names for a large file", &|repo| _ = repo.write("big.json", &big), &|repo| {
        repo.git(&["rm", "-q", "big.json"]);
        [0xf0, 0xf1].iter().for_each(|byte| write(repo, *byte));
    });
    // Git writes the name of this link with quotes.
    run("a link with an odd name", &|repo| link(repo, "l.sh"), &|repo| _ = repo.git(&["mv", "l.sh", "c\u{1}.sh"]));
}

#[test]
fn a_base_that_is_not_there_stops() {
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    assert_ne!(code(&repo.ci(NO_BASE, "pull_request")), 0);
}
