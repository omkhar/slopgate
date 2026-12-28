use slopgate::workflow_shape;

use crate::common::{Repo, WINDOW, block, keys, measured};

fn count(text: &str, metric: &str) -> usize {
    measured(&[("forms.py", text)]).of(metric).len()
}

#[test]
fn suppression_forms() {
    let style = [
        "import os  # noqa: F401",
        "# flake8: noqa",
        "# ruff: noqa",
        "//nolint",
        "// nolint:errcheck",
        "# type: ignore[x]",
        "# pylint: disable=x",
        "// eslint-disable-next-line",
        "// @ts-ignore",
        "// @ts-expect-error",
        "// @ts-nocheck",
        "# shellcheck disable=SC2086",
        "# shellcheck  disable=SC2086",
        "# pragma: no cover",
        "//lint:ignore SA1019 old",
        "//lint:file-ignore SA1019 old",
        "# pyright: ignore",
        "# pyre-ignore",
        "// biome-ignore lint: x",
        "/* istanbul ignore next */",
        "# fmt: off",
        "# NOQA",
        "# Type: Ignore",
        "#[allow(dead_code)]",
        "#![expect(unused)]",
    ];
    let security = [
        "x = 1  # nosec",
        "# nosemgrep",
        "# zizmor: ignore[x]",
        "// NOSONAR",
        "// nolint:errcheck,gosec",
        "key = 1  # gitleaks:allow",
        "# trivy:ignore:AVD-1",
        "# checkov:skip=CKV_1",
        "# tfsec:ignore:x",
        "run(x)  # noqa: E501, S603",
        "run(x)  # NOQA: S603",
        "x = 1  # NOSEC",
    ];
    let neither = ["# shellcheck source=x.sh", "x = no_cover", "# nothing to see", "#[derive(Debug)]"];
    let found = measured(&[("a.py", &style.join("\n")), ("b.py", &security.join("\n")), ("c.py", &neither.join("\n"))]);
    assert_eq!(found.of("suppressions").len(), style.len(), "{:?}", keys(&found, "suppressions"));
    assert_eq!(found.of("security_suppressions").len(), security.len(), "{:?}", keys(&found, "security_suppressions"));
    assert!(found.of("suppressions").iter().all(|item| item.file == "a.py"));
    assert!(found.of("security_suppressions").iter().all(|item| item.file == "b.py"));
}

#[test]
fn an_item_knows_its_line() {
    let files =
        [("a.py", "x = 1\ny = 2\nz = 3  # noqa\nw = 4  # nosec\n"), (".shellcheckrc", "# why\n\ndisable=SC1\n")];
    let head = measured(&files);
    let line = |metric: &str| head.of(metric)[0].line;
    assert_eq!((line("suppressions"), line("security_suppressions"), line("lint_config")), (3, 4, 3));
}

#[test]
fn todo_markers() {
    assert_eq!(count("# TODO: x\n# FIXME: x\n# XXX: x\n# HACK: x\n", "todo_markers"), 4);
    assert_eq!(count("# TODOS and hackers\n# MYTODO\n", "todo_markers"), 0);
}

#[test]
fn what_is_skipped() {
    let todo = "# TODO\n";
    let big = todo.repeat(200_000);
    let edge = format!("{}# TODO!\n", "#\n".repeat(((1 << 20) - 8) / 2));
    let over = format!("{edge}#\n");
    let repo = Repo::new(&[
        ("real.py", todo),
        ("vendor/x.py", todo),
        ("dist/y.js", todo),
        ("node_modules/z.js", todo),
        ("third_party/t.py", todo),
        ("target/debug/u.rs", todo),
        ("app.min.js", todo),
        ("package-lock.json", todo),
        ("go.sum", todo),
        ("a.lock", todo),
        ("notes.rb", todo),
        ("huge.rb", &big),
        ("vendor/huge.py", &big),
        ("README.md", todo),
        ("gone.py", todo),
        ("q\n::error::x.py", todo),
        ("big.py", &big),
        ("edge.py", &edge),
        ("over.py", &over),
    ]);
    std::os::unix::fs::symlink("real.py", repo.root.join("link.py")).expect("the link is made");
    std::fs::remove_file(repo.root.join("gone.py")).expect("the file is removed");
    std::fs::write(repo.root.join("bin.py"), b"\xff\xfe# TODO\n").expect("the file is written");
    repo.git(&["add", "link.py", "bin.py"]); // gone.py stays in the index but not on disk
    assert_eq!(edge.len(), 1 << 20, "a file of exactly 1 MiB is still read");
    let head = repo.measure();
    // Text that is not UTF-8 is still read, and a file that cannot be read is counted.
    assert_eq!(keys(&head, "todo_markers"), ["bin.py: \u{fffd}\u{fffd}# TODO", "edge.py: # TODO!", "real.py: # TODO"]);
    let unread = "too large or oddly named to read";
    let expected = [format!("big.py: {unread}"), format!("over.py: {unread}"), format!("q ::error::x.py: {unread}")];
    assert_eq!(keys(&head, "unmeasured_files"), expected);
}

#[test]
fn every_listed_suffix_is_read() {
    let suffixes = [
        ".go", ".py", ".sh", ".bash", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".rs", ".yml", ".yaml", ".service",
        ".timer", ".toml", ".json", ".jsonc", ".html", ".css", ".in", ".example", ".mod", ".txt", ".cfg", ".ini",
        ".conf", "",
    ];
    let names: Vec<String> = suffixes.iter().map(|suffix| format!("f{suffix}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "# TODO\n")).collect();
    assert_eq!(measured(&files).of("todo_markers").len(), suffixes.len());
}

#[test]
fn tests_count_todos_and_nothing_else() {
    let names = [
        "tests/a.py",
        "test/b.py",
        "testdata/c.py",
        "testutil/d.py",
        "fixtures/e.py",
        "mocks/f.py",
        "__tests__/g.py",
        "test_h.py",
        "test-i.sh",
        "conftest.py",
        "noxfile.py",
        "j_test.go",
        "k.test.js",
        "l.spec.ts",
        "m-test.py",
    ];
    let texts: Vec<String> = (0..names.len()).map(|n| format!("def orphan_{n}():\n    pass\n# TODO\n")).collect();
    let files: Vec<(&str, &str)> = names.iter().copied().zip(texts.iter().map(String::as_str)).collect();
    let head = measured(&files);
    assert_eq!(head.of("todo_markers").len(), names.len());
    assert_eq!(keys(&head, "orphan_definitions"), [] as [&str; 0]);
    assert_eq!(head.logic_lines, 0);
}

#[test]
fn a_shebang_makes_an_extensionless_file_code() {
    let head = measured(&[("deploy", "#!/bin/sh\nfoo() {\n  echo\n}\n"), ("plain", "bar() {\n  echo\n}\n")]);
    assert_eq!(keys(&head, "orphan_definitions"), ["deploy: foo"]);
}

#[test]
fn a_byte_order_mark_is_ignored() {
    let head = measured(&[("package.json", "\u{feff}{\"dependencies\": {\"a\": \"1\"}}")]);
    assert_eq!(keys(&head, "dependencies"), ["package.json: npm:a"]);
}

#[test]
fn definitions() {
    let head = measured(&[
        ("a.py", "def orphan_py():\n    pass\n\nasync def orphan_async():\n    pass\n\nclass OrphanCls:\n    pass\n"),
        ("b.go", "func orphanGo() {}\nfunc (s *S) OrphanMethod() {}\n"),
        ("c.js", "function orphanJs() {}\nexport async function orphanExport() {}\n"),
        ("d.sh", "orphan_sh() {\n  echo\n}\nfunction orphan_fn {\n  echo\n}\n"),
        (
            "g.rs",
            "fn orphan_rs() {}\npub(crate) const unsafe fn orphan_pub() {}\n#[test]\nfn held_by_an_attribute() {}\n",
        ),
        ("lib.py", "def only_tested():\n    pass\n"),
        ("tests/test_lib.py", "from lib import only_tested\n\n\ndef test_it():\n    only_tested()\n"),
        ("e.py", "def used():\n    pass\n\nused()\n"),
        ("f.py", "def main():\n    pass\n"),
    ]);
    assert_eq!(
        keys(&head, "orphan_definitions"),
        [
            "a.py: OrphanCls",
            "a.py: orphan_async",
            "a.py: orphan_py",
            "b.go: OrphanMethod",
            "b.go: orphanGo",
            "c.js: orphanExport",
            "c.js: orphanJs",
            "d.sh: orphan_fn",
            "d.sh: orphan_sh",
            "g.rs: orphan_pub",
            "g.rs: orphan_rs",
            "lib.py: only_tested",
        ]
    );
    assert_eq!(head.of("orphan_definitions")[1].line, 4);
}

#[test]
fn decorated_definitions_are_called_by_a_framework() {
    let text = "@app.route(\"/\")\ndef index():\n    pass\n\n@decorator\n@other\nclass Held:\n    @property\n    def prop(self):\n        pass\n\ndef bare():\n    pass\n";
    assert_eq!(keys(&measured(&[("app.py", text)]), "orphan_definitions"), ["app.py: bare"]);
    // the line before the first one is the last line, which must not count as its decorator
    assert_eq!(
        keys(&measured(&[("app.py", "def first():\n    pass\n@last")]), "orphan_definitions"),
        ["app.py: first"]
    );
}

#[test]
fn names_called_by_a_runtime() {
    let names = [
        "main",
        "init",
        "__init__",
        "TestX",
        "BenchmarkX",
        "ExampleX",
        "FuzzX",
        "test_x",
        "setUpClass",
        "tearDown",
        "do_GET",
        "String",
        "Error",
        "Unwrap",
        "Is",
        "As",
        "Len",
        "Less",
        "Swap",
        "Read",
        "Write",
        "Close",
        "ServeHTTP",
        "MarshalJSON",
        "UnmarshalJSON",
        "MarshalText",
        "UnmarshalText",
        "fmt",
        "from",
        "try_from",
        "from_str",
        "default",
        "drop",
        "next",
        "eq",
        "cmp",
        "partial_cmp",
        "hash",
        "deref",
    ];
    let text: String = names.iter().map(|name| format!("def {name}():\n    pass\n")).collect();
    assert_eq!(
        keys(&measured(&[("a.py", &format!("{text}def helper():\n    pass\n"))]), "orphan_definitions"),
        ["a.py: helper"]
    );
}

#[test]
fn a_name_in_a_comment_is_not_a_use() {
    for comment in ["# cleanup is done elsewhere", "// cleanup", "/* cleanup */", " * cleanup"] {
        let head = measured(&[("a.py", &format!("{comment}\ndef cleanup():\n    pass\n"))]);
        assert_eq!(keys(&head, "orphan_definitions"), ["a.py: cleanup"], "{comment}");
    }
    let head = measured(&[("a.rs", "#[derive(cleanup)]\nstruct S;\nfn cleanup() {}\n")]);
    assert_eq!(keys(&head, "orphan_definitions"), [] as [&str; 0], "an attribute is not a comment");
}

#[test]
fn a_block_counts_from_the_window_size() {
    for (size, expected) in [(WINDOW - 1, 0), (WINDOW, 2 * WINDOW)] {
        let a = format!("a_head()\n{}a_tail()\n", block("same", size));
        let b = format!("b_head()\n{}b_tail()\n", block("same", size));
        assert_eq!(measured(&[("a.py", &a), ("b.py", &b)]).of("duplicate_lines").len(), expected, "{size}");
    }
}

#[test]
fn a_file_does_not_duplicate_itself_but_a_copy_in_it_counts() {
    let dup = |text: &str| measured(&[("a.py", text)]).of("duplicate_lines").len();
    assert_eq!(dup(&"x()\n".repeat(2 * WINDOW - 1)), 0);
    let copy = block("same", WINDOW);
    assert_eq!(dup(&format!("{copy}{copy}")), 2 * WINDOW);
    assert_eq!(dup(&format!("{copy}gap()\n{copy}")), 2 * WINDOW);
}

#[test]
fn a_copy_with_other_indentation_is_still_a_copy() {
    let head = measured(&[("a.py", &block("    same", WINDOW)), ("b.py", &block("        same", WINDOW))]);
    assert_eq!(head.of("duplicate_lines").len(), 2 * WINDOW);
}

#[test]
fn imports_comments_and_brackets_carry_no_logic() {
    let text = ["import os\n".repeat(8), "# note\n".repeat(8), "}\n".repeat(8), "\"text\",\n".repeat(8)].concat();
    let head = measured(&[("a.py", &text), ("b.py", &text)]);
    assert_eq!(head.of("duplicate_lines").len(), 0);
    assert_eq!(head.logic_lines, 0);
}

#[test]
fn a_copy_with_other_names_counts_only_when_it_has_structure() {
    let structured = "if order.paid:\n    total += order.value * 2\nfor row in order.rows:\n    log(\"row\", row, total)\nwhile total > 9:\n    total = shrink(total)\nreturn total\n";
    let copies = |other: &str| measured(&[("a.py", structured), ("b.py", other)]).of("duplicate_lines").len();
    let renamed = structured.replace("order", "cart").replace("total", "_sum").replace("row", "line");
    assert_eq!(copies(&renamed), 14, "other names");
    let literals = structured.replace('2', "70").replace('9', "1.5").replace("\"row\"", "'a line'");
    assert_eq!(copies(&literals), 14, "other literals");
    assert_eq!(copies(&structured.replace("while", "if")), 0, "another keyword is other code");
    assert_eq!(copies(&structured.replace('>', "<")), 0, "another operator is other code");
    let head = measured(&[("a.py", structured), ("b.py", &renamed)]);
    let first = &head.of("duplicate_lines")[0];
    assert_eq!((first.key.as_str(), first.line), ("a.py: for row in order.rows:", 3));
    // Rows of a table and plain calls have one shape each, so other names make them other code.
    let table = |name: &str| (0..12).map(|n| format!("{name}_{n} = load(\"{name}\", {n})\n")).collect::<String>();
    assert_eq!(measured(&[("a.py", &table("red")), ("b.py", &table("blue"))]).of("duplicate_lines").len(), 0);
}

#[test]
fn lint_config_counts_the_lines_that_configure_a_linter() {
    let head = measured(&[
        (".shellcheckrc", "# why\ndisable=SC2086\n\ndisable=SC2046\n"),
        (".golangci.yml", "issues:\n  exclude-rules:\n    - linters: [gosec]\n"),
        ("sub/.eslintrc.json", "{\n  \"rules\": {\"no-eval\": \"off\"}\n}\n"),
        (".github/zizmor.yml", "rules:\n  x:\n    disable: true\n"),
        (
            "pyproject.toml",
            "[project]\nname = \"x\"\n[tool.ruff.lint]\nignore = [\"E\"]\n[tool.other]\nkey = 1\n[tool.mypy]\nignore_errors = true\n",
        ),
        ("setup.cfg", "[metadata]\nname = x\n[flake8]\n; why\nignore = E501\n[coverage:run]\nomit = x\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\n[lints.clippy]\nall = \"allow\"\n[workspace.lints.rust]\nunsafe_code = \"allow\"\n",
        ),
        ("config.yml", "disable=SC2086\n"),
        ("tests/.flake8", "[flake8]\nignore = E\n"),
    ]);
    assert_eq!(
        keys(&head, "lint_config"),
        [
            ".github/zizmor.yml: disable: true",
            ".github/zizmor.yml: rules:",
            ".github/zizmor.yml: x:",
            ".golangci.yml: - linters: [gosec]",
            ".golangci.yml: exclude-rules:",
            ".golangci.yml: issues:",
            ".shellcheckrc: disable=SC2046",
            ".shellcheckrc: disable=SC2086",
            "Cargo.toml: [lints.clippy]",
            "Cargo.toml: [workspace.lints.rust]",
            "Cargo.toml: all = \"allow\"",
            "Cargo.toml: unsafe_code = \"allow\"",
            "pyproject.toml: [tool.mypy]",
            "pyproject.toml: [tool.ruff.lint]",
            "pyproject.toml: ignore = [\"E\"]",
            "pyproject.toml: ignore_errors = true",
            "setup.cfg: [coverage:run]",
            "setup.cfg: [flake8]",
            "setup.cfg: ignore = E501",
            "setup.cfg: omit = x",
            "sub/.eslintrc.json: \"rules\": {\"no-eval\": \"off\"}",
            "sub/.eslintrc.json: {",
            "sub/.eslintrc.json: }",
            "tests/.flake8: [flake8]",
            "tests/.flake8: ignore = E",
        ]
    );
}

#[test]
fn a_workflow_keeps_its_shape_over_a_version_bump_and_a_move_to_another_runner() {
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let workflow = "jobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1\n      - run: make\n";
    let bumped = workflow
        .replace("@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1", "@dddddddddddddddddddddddddddddddddddddddd # v2")
        .replace("ubuntu-24.04", "ubuntu-26.04");
    assert_eq!(workflow_shape(&lines(workflow)), workflow_shape(&lines(&bumped)));
    for other in [
        workflow.replace("make", "true"),
        workflow.replace("actions/checkout", "evil/checkout"),
        format!("{workflow}      - run: x\n"),
        workflow.replace(" # v1", " # v1\r        continue-on-error: true"),
        workflow.replace(" # v1", " # v1 $Format:%n$"),
        workflow.replace("@aaaa", "@main-aaaa"),
        workflow.replace("ubuntu-24.04", "ubuntu-24.04\r    if: false"),
        workflow.replace("ubuntu-24.04", "macos-15"),
        workflow.replace("ubuntu-24.04", "self-hosted"),
        workflow.replace("ubuntu-24.04", "ubuntu-0"),
        workflow.replace(" ubuntu-24.04", ""),
        workflow.replace("@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1", ""),
        workflow.replace("@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "@aaaaaaa"),
    ] {
        assert_ne!(workflow_shape(&lines(workflow)), workflow_shape(&lines(&other)), "{other}");
    }
    let named =
        measured(&[(".github/workflows/ci.yml", workflow), (".github/workflows/gate.yml", "# runs slopgate\n")]);
    assert_eq!(named.of("gate_workflow").len(), 1);
    assert_eq!(named.of("gate_workflow")[0].file, ".github/workflows/gate.yml");
    let actions = measured(&[
        (".github/actions/zizmor/action.yml", workflow),
        (".github/actions/gate/action.yml", "# runs slopgate\n"),
        (".github/actions/slopgate/action.yaml", workflow),
        ("docs/slopgate.yml", "# runs slopgate\n"),
    ]);
    let files: Vec<&str> = actions.of("gate_workflow").iter().map(|item| item.file.as_str()).collect();
    assert_eq!(files, [".github/actions/gate/action.yml", ".github/actions/slopgate/action.yaml"]);
}
