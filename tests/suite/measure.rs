use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;

use slopgate::{GATED, Measured, Tools, gate::compare, measure, workflow_shape};

use crate::common::{GATE_ACTION, GATE_WORKFLOW, Repo, WINDOW, block, failing, keys, measured};

fn count(text: &str, metric: &str) -> usize {
    measured(&[("forms.py", text)]).all(metric).len()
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
        "#![cfg_attr(test, allow(dead_code))]",
        "// oxlint-disable-next-line no-console",
        "// tslint:disable:no-any",
        "/* stylelint-disable */",
        "<!-- markdownlint-disable MD013 -->",
        "// cspell:disable",
        "# yamllint disable rule:line-length",
        "// deno-lint-ignore no-explicit-any",
        "# skipcq: PYL-W0603",
        "import os  # nopep8",
        "# mypy: ignore-errors",
        "# ty: ignore[x]",
        "/* c8 ignore next */",
        "/* v8 ignore start */",
        "// prettier-ignore",
        "# pylint: skip-file",
        "import a  # isort:skip",
        "x = 1  # fmt: skip",
        "# yapf: disable",
        "x=1 # coverage: ignore[xtrace]",
        "x = 1  # pragma: no mutate",
        "//revive:disable:exported",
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
        "run(x)  # lgtm[py/command-line-injection]",
        "run(x)  # codeql[py/command-line-injection]",
        "key = 1  # ggignore",
        "key = 1  # trufflehog:ignore",
        "key = 1  # pragma: allowlist secret",
        "// DevSkim: ignore DS126858",
        "//gosec:disable G101",
        "# hadolint ignore=DL3008",
        "# bearer:disable x",
        "# kics-scan ignore-line",
    ];
    let neither = [
        "# LGTM, with a [link]",
        "run('mypy --ignore-missing-imports')",
        "run('codespell --ignore-words-list=a')",
        "# yamllint disable-line rule:line-length",
        "read('.prettierignore')",
        "coverage = ignored",
        "# shellcheck source=x.sh",
        "x = no_cover",
        "# nothing to see",
        "#[derive(Debug)]",
    ];
    let found = measured(&[("a.py", &style.join("\n")), ("b.py", &security.join("\n")), ("c.py", &neither.join("\n"))]);
    assert_eq!(found.all("suppressions").len(), style.len(), "{:?}", keys(&found, "suppressions"));
    assert_eq!(found.all("security_suppressions").len(), security.len(), "{:?}", keys(&found, "security_suppressions"));
    assert!(found.all("suppressions").iter().all(|item| item.file == "a.py"));
    assert!(found.all("security_suppressions").iter().all(|item| item.file == "b.py"));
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
    let unread = "cannot be read";
    let expected = ["big.py", "link.py", "over.py", "q ::error::x.py"].map(|name| format!("{name}: {unread}"));
    assert_eq!(keys(&head, "unmeasured_files"), expected);
}

#[test]
fn every_name_and_encoding_is_read_or_counted() {
    let todo = "x = 1  # TODO\n";
    let repo = Repo::new(&[
        ("app.min.py", todo),
        ("lone_return.js", "/* istanbul\rignore next */\r\n"),
        ("go.mod", "module x\nrequire\rexample.com/e v1.0.0\n"),
        (".github/workflows/lone_return.yml", "steps:\n  - run: x\r  - uses: e/f@v1\r\n"),
        ("encoded.py", todo),
        ("by_macro.py", todo),
        (".github/workflows/test_x.yml", "steps:\n  - uses: a/b@v1\n"),
        (".github/actions/dist/action.yml", "steps:\n  - uses: c/d@v1\n"),
        (
            ".gitattributes",
            "[attr]odd working-tree-encoding=UTF-16LE\nencoded.py working-tree-encoding=UTF-7\nby_macro.py odd\n*.min.py text eol=crlf\n",
        ),
    ]);
    let odd = std::ffi::OsStr::from_bytes(b"b\xff.py");
    std::fs::write(repo.root.join(odd), todo).expect("the file is written");
    repo.git(&["add", "-A"]);
    let head = repo.measure();
    let todo = ["app.min.py: x = 1  # TODO", "by_macro.py: x = 1  # TODO", "encoded.py: x = 1  # TODO"];
    assert_eq!(keys(&head, "todo_markers"), todo);
    assert_eq!(keys(&head, "unmeasured_files"), ["b\u{fffd}.py: cannot be read"]);
    assert_eq!(keys(&head, "suppressions"), ["lone_return.js: /* istanbul ignore next */"]);
    assert_eq!(keys(&head, "dependencies"), ["action:a/b", "action:c/d", "action:e/f", "go.mod: go:example.com/e"]);
}

#[test]
fn an_attribute_or_a_name_does_not_change_what_is_measured() {
    let gate = "steps:\n  - uses: omkhar/slopgate@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1\n";
    // In UTF-16 these characters are the bytes of "# TODO\n\n".
    let wide = "\u{2023}\u{4f54}\u{4f44}\u{0a0a}";
    let files = [
        (".github/workflows/slopgate.yml", gate),
        ("app.py", "x = 1  # nosec\n"),
        ("odd\u{fffd}.py", "# TODO\n"),
        (
            ".github/workflows/id.yml",
            "steps:\n  - {\"name\":\"$Id: x\",\"uses\":\"a/b@v1\",\"with\":{\"a\":\"1 $\"}}\n",
        ),
        (
            ".github/workflows/two.yml",
            "steps:\n  - {\"name\":\"$Id: x\",\"uses\":\"c/d@v1\",\"with\":{\"a\":\"1 $\"}}\n",
        ),
    ];
    let plain = measured(&files);
    let utf8 = [&files[..], &[(".gitattributes", "* working-tree-encoding=UTF-8\n")]].concat();
    assert_eq!(measured(&utf8).items, plain.items);
    let actions = ["action:a/b", "action:c/d", "action:omkhar/slopgate"];
    assert_eq!(keys(&plain, "dependencies"), actions);
    assert_eq!(keys(&plain, "todo_markers"), ["odd\u{fffd}.py: # TODO"]);

    let repo = Repo::new(&utf8);
    let attributes = "*.py working-tree-encoding=UTF-16LE\n.github/** ident\ntwo.yml working-tree-encoding=UTF-8\n";
    std::fs::write(repo.root.join(".gitattributes"), attributes).expect("the file is written");
    std::fs::write(repo.root.join("wide.py"), "# TODO\n\n").expect("the file is written");
    repo.git(&["add", ".gitattributes", "wide.py"]);
    assert_eq!(repo.git(&["show", ":0:wide.py"]), wide.trim());
    repo.git(&["commit", "-q", "-m", "attributes"]);
    let checkout = repo.root.join(".git/checkout");
    repo.git(&["worktree", "add", "-q", "--detach", &checkout.display().to_string()]);
    for name in ["id.yml", "two.yml"] {
        let text = std::fs::read_to_string(checkout.join(".github/workflows").join(name)).expect("the file is read");
        assert!(!text.contains("uses"), "git did not change {name}: {text}");
    }
    let head = measure(&checkout, &Tools::default()).expect("the checkout is measured");
    assert_eq!(keys(&head, "security_suppressions"), keys(&plain, "security_suppressions"));
    assert_eq!(keys(&head, "dependencies"), actions);
    assert_eq!(keys(&head, "todo_markers"), ["odd\u{fffd}.py: # TODO", "wide.py: # TODO"]);
}

#[test]
fn each_entry_in_the_folder_of_the_gate_is_counted() {
    let repo = Repo::new(&[
        (".github/actions/slopgate/README.md", "x\n"),
        (".github/actions/slopgate/action.yml", "name: x\n"),
        (".github/actions/other/README.md", "x\n"),
        ("app.py", "x = 1\n"),
    ]);
    std::os::unix::fs::symlink("x", repo.root.join(".github/actions/slopgate/action.yaml")).expect("the link is made");
    repo.git(&["add", "-A"]);
    let head = repo.measure();
    let files: Vec<&str> = head.of("gate_workflow").iter().map(|item| item.file.as_str()).collect();
    let folder = ".github/actions/slopgate";
    assert_eq!(files, ["README.md", "action.yaml", "action.yml"].map(|name| format!("{folder}/{name}")));
    assert!(head.of("gate_workflow")[1].key.contains("file 120000 "), "{:?}", head.of("gate_workflow"));
}

#[test]
fn lint_config_reads_dotted_and_quoted_keys() {
    let pyproject = "tool.vulture.ignore_names = [\"*\"]\n\"tool\" . ruff.lint.ignore = [\"ALL\"]\n[project]\nname = \"x\"\n[\"tool\".\"mypy\"]\nstrict = false\n[project.optional-dependencies]\nruff = [\"ruff\"]\n[tool]\npylint.disable = \"all\"\nother.x = 1\n";
    let cargo = "lints.clippy.all = \"allow\"\nworkspace.lints.rust.x = \"allow\"\n[package]\nname = \"x\"\n";
    let head =
        measured(&[("pyproject.toml", pyproject), ("Cargo.toml", cargo), ("a/pyproject.toml", "tool = {ruff = {}}\n")]);
    let expected = [
        "Cargo.toml: lints.clippy.all = \"allow\"",
        "Cargo.toml: workspace.lints.rust.x = \"allow\"",
        "a/pyproject.toml: tool = {ruff = {}}",
        "pyproject.toml: \"tool\" . ruff.lint.ignore = [\"ALL\"]",
        "pyproject.toml: [\"tool\".\"mypy\"]",
        "pyproject.toml: pylint.disable = \"all\"",
        "pyproject.toml: strict = false",
        "pyproject.toml: tool.vulture.ignore_names = [\"*\"]",
    ];
    assert_eq!(keys(&head, "lint_config"), expected);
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
        (
            "setup.cfg",
            "[metadata]\nname = x\n[flake8]\n; why\nignore = E501\n[coverage:run]\nomit = x\n[pylint MESSAGES CONTROL]\ndisable = all\n",
        ),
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
            "setup.cfg: [pylint MESSAGES CONTROL]",
            "setup.cfg: disable = all",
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
    // Gated repositories write a pin and a runner in these ways too.
    for same in [
        workflow.replace(" # v1", "  # v1"),
        workflow.replace(" # v1", " # 7.0.1"),
        workflow.replace("ubuntu-24.04", "ubuntu-latest"),
    ] {
        assert_eq!(workflow_shape(&lines(workflow)), workflow_shape(&lines(&same)), "{same}");
    }
    for other in [
        workflow.replace("make", "true"),
        workflow.replace("actions/checkout", "evil/checkout"),
        format!("{workflow}      - run: x\n"),
        workflow.replace(" # v1", " # v1\r        continue-on-error: true"),
        workflow.replace(" # v1", " # v1 $Format:%n$"),
        workflow.replace(" # v1", " # v1$Format:%n$"),
        workflow.replace(" # v1", ""),
        workflow.replace(" # v1", "a # v1"),
        workflow.replace("ubuntu-24.04", "ubuntu-22.04"),
        workflow.replace("@aaaa", "@main-aaaa"),
        workflow.replace("ubuntu-24.04", "ubuntu-24.04\r    if: false"),
        workflow.replace("ubuntu-24.04", "macos-15"),
        workflow.replace("ubuntu-24.04", "self-hosted"),
        workflow.replace("ubuntu-24.04", "ubuntu-0"),
        workflow.replace("ubuntu-24.04", "ubuntu-24.04-large"),
        workflow.replace(" # v1", " # main"),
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

/// The steps of `consumer/action.yml` with `more` after them, in the action of the gate.
fn gate_action(more: &str) -> Measured {
    let action = "name: slopgate\ndescription: Hold the pins of the gate outside the workflow file, so that the token of a job can merge an update.\nruns:\n  using: composite\n  steps:\n    # The gate compares the merge commit with its base, so it needs the history.\n    - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n      with:\n        fetch-depth: 0\n        persist-credentials: false\n    - uses: omkhar/slopgate@3b0ce5850a0d1a925780f784312ff0b10a225633 # v2.1.0\n";
    measured(&[(GATE_ACTION, &format!("{action}{more}"))])
}

#[test]
fn two_gate_files_never_share_a_key() {
    // These two have the same 64-bit `DefaultHasher` value.
    let comment = gate_action("    # rev 72ceda87249356f4\n");
    let switched_off = gate_action("      continue-on-error: true\n    # rev 4e8438a0ffe078d3\n");
    assert_eq!(failing(&comment, &switched_off), ["gate_workflow"]);
    // A line end and the text `\n` stay different.
    assert_eq!(failing(&gate_action("# a\n# b\n"), &gate_action("# a\\n=# b\n")), ["gate_workflow"]);
    // The report shows the short digest, also when it is the same for both.
    let report = compare(&comment, &switched_off, &BTreeSet::new(), &GATED).report;
    let shown = format!("{GATE_ACTION}: workflow d893478a562ae304\n");
    assert!(report.contains(&format!("- `gate_workflow` {shown}- `gate_workflow` removed {shown}")), "{report}");
    assert!(!report.contains("rev"), "{report}");
}

#[test]
fn the_mode_and_a_mark_of_a_gate_file_are_frozen() {
    let gate = "steps:\n  - uses: omkhar/slopgate@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1\n";
    let files = [(GATE_WORKFLOW, gate), (GATE_ACTION, gate), (".github/run.sh", "true\n")];
    let repo = Repo::new(&files);
    let before = repo.measure();
    assert_eq!(before.of("gate_workflow").len(), 2);
    assert!(!before.keys("gate_workflow").concat().contains("byte order mark"));
    repo.git(&["update-index", "--chmod=+x", ".github/run.sh"]);
    assert_eq!(failing(&before, &repo.measure()), [] as [&str; 0], "another file");
    for name in [GATE_WORKFLOW, GATE_ACTION] {
        repo.git(&["update-index", "--chmod=+x", name]);
        assert_eq!(failing(&before, &repo.measure()), ["gate_workflow"], "{name}");
        repo.git(&["update-index", "--chmod=-x", name]);
        repo.write(name, &format!("\u{feff}{gate}"));
        assert_eq!(failing(&before, &repo.measure()), ["gate_workflow"], "{name}");
        repo.write(name, &gate.replace('\n', "\r\n"));
        assert_eq!(failing(&before, &repo.measure()), [] as [&str; 0], "{name}");
    }
}

#[test]
fn a_test_path_under_github_is_read_whatever_its_type() {
    let head = measured(&[
        (".github/tests/notes.md", "x  # nosec\nhelper\n"),
        (".github/scripts/test_deploy.rb", "# TODO\n"),
        (".github/scripts/deploy.rb", "# TODO\n"),
        (".github/tests/action.yml", "steps:\n  - uses: a/b@v1\n"),
        ("app.py", "def helper():\n    pass\n"),
    ]);
    assert_eq!(keys(&head, "security_suppressions"), [".github/tests/notes.md: x  # nosec"]);
    assert_eq!(keys(&head, "todo_markers"), [".github/scripts/test_deploy.rb: # TODO"]);
    assert_eq!(keys(&head, "dependencies"), ["action:a/b"]);
    assert_eq!(keys(&head, "orphan_definitions"), ["app.py: helper"], "a test is not a use");
}

#[test]
fn a_link_that_would_be_read_is_counted() {
    let repo = Repo::new(&[("go.mod", "module x\n"), ("docs/a.txt", "x\n"), ("tests/x.py", "x\n")]);
    let before = repo.measure();
    let link = |target: &str, name: &str| {
        _ = std::fs::remove_file(repo.root.join(name));
        std::os::unix::fs::symlink(target, repo.root.join(name)).expect("the link is made");
        repo.git(&["add", name]);
    };
    // A page is not read.
    link("docs/a.txt", "CLAUDE.md");
    assert_eq!(repo.measure().items, before.items);
    repo.commit(&[("go.mod.real", "module x\nrequire example.com/e v1.0.0\n")], "real");
    link("go.mod.real", "go.mod");
    link("no-such-file", "tests/data.golden");
    link("docs", "manual");
    let head = repo.measure();
    assert_eq!(
        keys(&head, "unmeasured_files"),
        ["go.mod", "manual", "tests/data.golden"].map(|name| format!("{name}: cannot be read"))
    );
}

#[test]
fn a_line_that_git_changes_on_checkout_counts_in_both_texts() {
    let notes = "$Id$\n# TODO a\n# TODO b $Id$ # noqa # nosec\n";
    let repo = Repo::new(&[("notes.txt", notes), ("latin.py", "x = \"\u{e9}\"  # TODO \u{e9}\n")]);
    let check_out_again = || {
        for name in ["notes.txt", "latin.py"] {
            std::fs::remove_file(repo.root.join(name)).expect("the file is removed");
        }
        repo.git(&["checkout", "-q", "--", "notes.txt", "latin.py"]);
    };
    repo.write(".gitattributes", "*.txt ident\nlatin.py working-tree-encoding=ISO-8859-1\n");
    repo.git(&["add", ".gitattributes"]);
    repo.git(&["commit", "-q", "-m", "attributes"]);
    check_out_again();
    assert!(std::fs::read_to_string(repo.root.join("notes.txt")).expect("text").starts_with("$Id: "));
    assert!(std::fs::read_to_string(repo.root.join("latin.py")).is_err(), "it is not UTF-8");
    let before = repo.measure();
    assert_eq!(before.of("todo_markers").len(), 6, "each text counts");
    assert_eq!(before.all("security_suppressions").len(), 2);
    // Without the attributes there is one text, and what goes with them pays for nothing.
    repo.git(&["rm", "-q", ".gitattributes"]);
    check_out_again();
    assert_eq!(repo.measure().of("todo_markers").len(), 3);
    repo.write("app.py", "# TODO c\n");
    repo.git(&["add", "app.py"]);
    assert_eq!(failing(&before, &repo.measure()), ["todo_markers"]);
}

#[test]
fn a_manifest_that_the_archive_rewrites_is_counted() {
    let hidden = "steps:\n  - run: echo $Format:%n  - uses: evil/anything@main$\n";
    let files = |attributes| {
        [
            (".gitattributes", attributes),
            ("ci/setup/action.yml", hidden),
            ("ci/setup/requirements.txt", "a # $Format:%n evil$\n"),
            ("plain/action.yml", "steps:\n  - run: x\n"),
            ("version.py", "commit = \"$Format:%H$\"\n"),
            ("tools/run.sh", "echo # $Format:%B$\n"),
            ("tools/run.bash", "echo # $Format:%B$\n"),
            ("tools/plain.sh", "echo\n"),
            (".github/actions/a/run.py", "x = 1  # $Format:%B$\n"),
        ]
    };
    let head = measured(&files("* export-subst\n"));
    let expected = [
        ".github/actions/a/run.py",
        "ci/setup/action.yml",
        "ci/setup/requirements.txt",
        "tools/run.bash",
        "tools/run.sh",
    ];
    assert_eq!(keys(&head, "unmeasured_files"), expected.map(|name| format!("{name}: cannot be read")));
    // The rest of the text is still read, and without the attribute git changes nothing.
    assert_eq!(keys(&head, "dependencies"), ["ci/setup/requirements.txt: pip:a"]);
    assert_eq!(keys(&measured(&files("* -export-subst\n")), "unmeasured_files"), [] as [&str; 0]);
}

#[test]
fn a_pointer_of_git_lfs_in_place_of_a_file_that_is_read_is_counted() {
    let pointer =
        |oid: &str| format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 9\n", oid.repeat(64));
    for name in [
        "run.sh",
        "tests/test_a.py",
        "go.mod",
        "go.work",
        "package.json",
        ".github/actions/a/helper",
        ".github/tests/a.pl",
    ] {
        let sides = ["x\n", &pointer("a"), &pointer("b"), &format!("\u{a0}\n{}", pointer("a"))]
            .map(|text| measured(&[(name, text)]));
        let [plain, one, two, blank] = &sides;
        for (base, head) in [(plain, one), (one, two), (plain, blank)] {
            assert!(failing(base, head).contains(&"unmeasured_files"), "{name}");
        }
        assert_eq!(failing(one, one), [""; 0], "{name}");
    }
    let (plain, one) = (measured(&[("a.json", "{}\n"), ("a.png", "x\n")]), pointer("a"));
    assert_eq!(failing(&plain, &measured(&[("a.json", &one), ("a.png", &one)])), [""; 0], "data");
    // Git LFS reads no pointer that is longer.
    let late = format!("{}{one}", "\n".repeat(1024));
    assert_eq!(keys(&measured(&[("a.sh", &late)]), "unmeasured_files"), [""; 0]);
}

#[test]
fn an_escape_in_a_quoted_key_does_not_hide_a_linter() {
    let head = measured(&[
        ("pyproject.toml", "[\"\\u0074ool\".ruff.lint]\nignore = [\"E\"]\n[project]\nname = \"\\u0074ool\"\n"),
        ("Cargo.toml", "\"\\U0000006cints\".clippy.all = \"allow\"\n[\"l\\x69nts\".rust]\n"),
    ]);
    let expected = [
        "Cargo.toml: \"\\U0000006cints\".clippy.all = \"allow\"",
        "Cargo.toml: [\"l\\x69nts\".rust]",
        "pyproject.toml: [\"\\u0074ool\".ruff.lint]",
        "pyproject.toml: ignore = [\"E\"]",
    ];
    assert_eq!(keys(&head, "lint_config"), expected);
}

#[test]
fn a_dependency_after_any_line_end_is_read() {
    let step = |end: &str| format!("steps:\n  - run: x{end}  - uses: a/b@v1\n");
    for end in ["\r", "\u{85}", "\u{2028}", "\u{2029}"] {
        let head = measured(&[(".github/workflows/a.yml", &step(end))]);
        assert_eq!(keys(&head, "dependencies"), ["action:a/b"], "{end:?}");
    }
    // pip ends a line at each of these too, and at three control characters.
    for end in ["\r", "\u{b}", "\u{c}", "\u{1c}", "\u{1d}", "\u{1e}", "\u{85}", "\u{2028}", "\u{2029}"] {
        let head = measured(&[("requirements.txt", &format!("a # x{end}b\n"))]);
        assert_eq!(keys(&head, "dependencies"), ["requirements.txt: pip:a", "requirements.txt: pip:b"], "{end:?}");
    }
    // Each reading counts alone: JSON allows such a character in a string.
    let package = "{\"name\": \"\u{2028}\", \"dependencies\": {\"a\": \"1\"}}";
    assert_eq!(keys(&measured(&[("package.json", package)]), "dependencies"), ["package.json: npm:a"]);
    // TOML does not end a line there, so what follows is still in the section.
    let toml = "[tool.ruff]\nx = \"\u{2028}[project]\"\nignore = [\"E\"]\n";
    assert_eq!(measured(&[("pyproject.toml", toml)]).of("lint_config").len(), 3);
}

#[test]
fn a_new_link_passes_only_when_it_hides_nothing() {
    let sh = "#!/bin/sh\necho\n";
    let files = [
        ("x.sh", sh),
        ("bin/keep", "x\n"),
        ("sub/y.py", "y = 1\n"),
        ("z.txt", sh),
        ("requirements.txt", "a\n"),
        (".flake8", "[flake8]\n"),
        ("tests/t.py", "t = 1\n"),
        ("vendor/v.py", "v = 1\n"),
        ("testdata/d.py", "d = 1\n"),
        ("data.rb", "x\n"),
        (".github/run.sh", sh),
        ("nul.py", "\0\n"),
        ("setup.cfg", "x\n"),
        ("other.py", "z = 1\n"),
    ];
    let repo = Repo::new(&files);
    std::fs::write(repo.root.join("latin.py"), b"x = '\xe9'\n").expect("the file is written");
    std::os::unix::fs::symlink("x.sh", repo.root.join("chain.sh")).expect("the link is made");
    std::os::unix::fs::symlink("sub", repo.root.join("folder")).expect("the link is made");
    repo.commit(&[], "more");
    let before = repo.measure();
    let link = |target: &str, name: &str| {
        let path = repo.write(name, "");
        std::fs::remove_file(&path).expect("the file is removed");
        std::os::unix::fs::symlink(target, path).expect("the link is made");
        repo.git(&["add", "-A"]);
    };
    let drop_link = |name: &str| _ = repo.git(&["rm", "-q", "-f", name]);
    let absolute = repo.root.join("x.sh").display().to_string();
    let outside = format!("../{}/x.sh", repo.root.file_name().expect("a name").to_string_lossy());
    for (target, name) in [
        ("../x.sh", "bin/x"),
        ("sub/y.py", "y.py"),
        ("t.py", "tests/u.py"),
        ("gone.sh", "l.sh"),
        (absolute.as_str(), "l.sh"),
        (outside.as_str(), "l.sh"),
        ("chain.sh", "l.sh"),
        ("folder/y.py", "l.py"),
        ("folder/../x.sh", "l.sh"),
        ("vendor/v.py", "l.py"),
        ("data.rb", "l.py"),
        ("nul.py", "l.py"),
        ("latin.py", "l.py"),
        ("z.txt", "l.sh"),
        ("z.txt", "l"),
        ("x.sh", "l.txt"),
        ("../requirements.txt", "bin/requirements.txt"),
        ("requirements.txt", "l.txt"),
        ("z.txt", "requirements-dev.txt"),
        (".flake8", "l"),
        ("bin/keep", ".shellcheckrc"),
        ("setup.cfg", "l.cfg"),
        ("tests/t.py", "l.py"),
        ("../sub/y.py", "tests/l.py"),
        ("../testdata/d.py", "tests/l.py"),
        (".github/run.sh", "l.sh"),
        ("../x.sh", ".github/l.sh"),
    ] {
        link(target, name);
        let head = repo.measure();
        assert_eq!(failing(&before, &head)[..1], ["unmeasured_files"], "{name} -> {target}");
        let report = compare(&before, &head, &BTreeSet::new(), &["unmeasured_files"]).report;
        assert!(report.contains(&format!("- `unmeasured_files` {name}: cannot be read\n")), "{report}");
        drop_link(name);
    }

    // Once the link is there, its target may change, and the link may not.
    link("sub/y.py", "l.py");
    link("x.sh", "l.txt");
    let head = repo.measure();
    repo.write("sub/y.py", "y = 3\n");
    repo.git(&["add", "-A"]);
    assert_eq!(failing(&head, &repo.measure()), [""; 0]);
    for (target, name) in [("other.py", "l.py"), ("z.txt", "l.txt")] {
        let before = repo.measure();
        drop_link(name);
        link(target, name);
        assert_eq!(failing(&before, &repo.measure()), ["unmeasured_files"], "{name}");
    }
}

#[test]
fn a_text_that_only_the_checkout_has_counts() {
    let repo = Repo::new(&[("ruff.toml", "select = ['A']\n")]);
    let before = repo.measure();
    repo.commit(
        &[(".gitattributes", "ruff.toml working-tree-encoding=UTF-7\n"), ("ruff.toml", "select = ['A+']\n")],
        "encoding",
    );
    assert_eq!(failing(&before, &repo.measure()), ["lint_config"]);
}

#[test]
fn code_that_the_checkout_has_in_another_encoding_is_counted() {
    let repo = Repo::new(&[("a.py", "x = 1\n"), ("b.py", "x = \"\u{e9}\"\n"), ("c.txt", "\u{e9}\n")]);
    let before = repo.measure();
    let check_out = |encoding: &str| {
        repo.write(".gitattributes", &format!("[abc].* working-tree-encoding={encoding}\n"));
        repo.git(&["add", ".gitattributes"]);
        for name in ["a.py", "b.py", "c.txt"] {
            std::fs::remove_file(repo.root.join(name)).expect("the file is removed");
        }
        repo.git(&["checkout", "-q", "--", "a.py", "b.py", "c.txt"]);
        repo.measure()
    };
    let head = check_out("UTF-16");
    assert_eq!(keys(&head, "unmeasured_files"), ["a.py: cannot be read", "b.py: cannot be read"]);
    assert_eq!(failing(&before, &head), ["unmeasured_files"]);
    // A text that is the same in both encodings is read.
    assert_eq!(keys(&check_out("ISO-8859-1"), "unmeasured_files"), ["b.py: cannot be read"]);
    assert_eq!(keys(&check_out("UTF-8"), "unmeasured_files"), [""; 0]);
}

#[test]
fn a_package_json_that_cannot_be_read_and_a_submodule_are_counted() {
    let good = r#"{"dependencies": {"a": "1"}}"#;
    let repo = Repo::new(&[("package.json", good), ("web/package.json", "{bad")]);
    let before = repo.measure();
    assert_eq!(keys(&before, "unmeasured_files"), ["web/package.json: cannot be read"]);
    for bad in [r#""x": "\ud800", "#, r#""x": 1e999, "#, r#""x": "#] {
        repo.write("package.json", &good.replacen('{', &format!("{{{bad}"), 1));
        assert_eq!(failing(&before, &repo.measure()), ["unmeasured_files"], "{bad}");
    }
    repo.write("package.json", good);
    repo.write("web/package.json", good);
    assert_eq!(failing(&before, &repo.measure()), ["dependencies"], "a file that is read again declares its packages");
    repo.write("web/package.json", "{bad");
    for (name, fails) in [("lib/x", true), (".github/actions/x", true), ("third_party/x", false)] {
        let link = format!("160000,{},{name}", repo.base_sha);
        repo.git(&["update-index", "--add", "--cacheinfo", &link]);
        assert_eq!(!failing(&before, &repo.measure()).is_empty(), fails, "{name}");
        repo.git(&["update-index", "--force-remove", name]);
    }
}

#[test]
fn a_submodule_counts_by_its_path_and_in_the_github_folder_by_its_commit() {
    let (one, two) = ("1".repeat(40), "2".repeat(40));
    for (name, stops) in [("lib", &[][..]), (".github/actions/lib", &["unmeasured_files"])] {
        let repo = Repo::new(&[(".gitmodules", "[submodule \"a\"]\n")]);
        let set = |commit: &str, name: &str| {
            _ = repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{commit},{name}")]);
        };
        set(&one, name);
        let base = repo.measure();
        set(&two, name);
        assert_eq!(failing(&base, &repo.measure()), stops, "another commit of {name}");
        set(&one, name);
        set(&one, "other");
        assert_eq!(failing(&base, &repo.measure()), ["unmeasured_files"], "a new one");
    }
}

#[test]
fn each_edit_of_the_addresses_of_submodules_counts_and_nothing_reads_them() {
    let text = |url: &str| format!("[submodule \"a\"]\n\tpath = lib\n\turl = {url}\n");
    let repo = Repo::new(&[(".gitmodules", &text("https://a.example/lib"))]);
    repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},lib", "1".repeat(40))]);
    let base = repo.measure();
    // The second one would never end.
    for text in [text("https://b.example/lib"), "[include]\n\tpath = /dev/stdout\n".to_owned()] {
        repo.write(".gitmodules", &text);
        repo.git(&["add", ".gitmodules"]);
        assert_eq!(failing(&base, &repo.measure()), ["unmeasured_files"], "{text}");
    }
}

#[test]
fn an_unreadable_file_has_a_mark_where_version_2_5_0_reads_none() {
    let long = "x".repeat(4096);
    let format = "$Format:%B$\n";
    let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 9\n", "a".repeat(64));
    let big = "// a line\n".repeat(120_000);
    for (name, text, is_new) in [
        (".github/a.yml", format, true),
        (".github/workflows/a.yml", format, false),
        ("a.sh", format, true),
        ("go.mod", format, false),
        ("go.work", &long, true),
        ("a.sh", &long, false),
        ("a.sh", &pointer, true),
        ("go.work", &big, true),
        ("a.go", &big, false),
        (".github/tests/a.pl", &big, false),
        (".github/tests/go.work", &big, false),
    ] {
        let head = measured(&[(".gitattributes", "* export-subst\n"), (name, text)]);
        let items = &head.more["unmeasured_files"];
        assert_eq!(items.len(), 1, "{name}");
        assert_eq!((items[0].key.ends_with('\n'), items[0].is_old), (is_new, !is_new), "{name}");
        assert!(!items[0].text().ends_with('\n'));
    }
}

#[test]
fn a_hash_or_a_date_in_an_archive_hides_nothing_in_a_script() {
    let count = |name: &str, text: &str| {
        measured(&[(".gitattributes", "* export-subst\n"), (name, text)])
            .more
            .get("unmeasured_files")
            .map_or(0, Vec::len)
    };
    for (text, expected) in [
        ("A='$Format:%H$'", 0),
        ("A='$Format:%h %ci, %at_%cd$'\nB=$Format:%T$", 0),
        ("A='$Format:%H$'\nB='$Format:%D$'", 1),
        ("A='$Format:%s$'", 1),
        ("A='$Format:%an$'", 1),
        ("A='$Format:%(describe)$'", 1),
        ("A='$Format:%h%n$'", 1),
        ("A='$Format:%h a$'", 1),
        ("A='$Format:%h\n%h$'", 1),
        ("A='$Format:%h", 1),
    ] {
        assert_eq!(count("a.sh", text), expected, "{text}");
    }
    // An action and a manifest are read from the archive.
    assert_eq!(count(".github/a.yml", "a: $Format:%H$\n"), 1);
    assert_eq!(count(".github/a.sh", "A='$Format:%H$'\n"), 1);
}
