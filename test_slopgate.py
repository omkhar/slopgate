"""Evals for the gate: it must stop each class of slop and pass ordinary work.

The classes of slop are in SLOP and the ordinary work is in CLEAN. The other
tests pin one rule each: what is read, how a manifest is parsed, how the base
and the trailers are found. A rule that no test pins is a rule to delete.
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

import slopgate

HERE = pathlib.Path(slopgate.__file__).resolve().parent
BLOCK = "\n".join(f"    total = step_{n}(total, value)" for n in range(7))
BASE = {
    "app.py": f"def run(value):\n    total = 0\n{BLOCK}\n    return total\n\nrun(1)\n",
    "requirements.txt": "requests==2.0\n",
    "README.md": "# demo\n",
    "tests/test_app.py": "def test_run():\n    assert True\n",
}
# name -> (files to write over BASE, the one metric that must catch it)
SLOP = {
    "suppression": ({"app.py": BASE["app.py"] + "import os  # noqa: F401\n"}, "suppressions"),
    "todo": ({"app.py": BASE["app.py"] + "# TODO: handle errors\n"}, "todo_markers"),
    "dependency": ({"requirements.txt": "requests==2.0\nleft-pad==1.0\n"}, "dependencies"),
    "copy_paste": ({"other.py": f"def again(value):\n    total = 0\n{BLOCK}\n    return total\n\nagain(1)\n"}, "duplicate_lines"),
    "dead_code": ({"app.py": BASE["app.py"] + "\ndef never_called():\n    return 1\n"}, "orphan_definitions"),
}
CLEAN = {
    "used_function": {"app.py": BASE["app.py"] + "\ndef helper():\n    return 1\n\nhelper()\n"},
    "version_bump": {"requirements.txt": "requests==3.0\n"},
    "docs": {"README.md": "# demo\n\nTODO list of the week\n"},
    "repetitive_test": {"tests/test_more.py": BASE["app.py"]},
    "deletion": {"app.py": "def run(value):\n    return value\n\nrun(1)\n"},
}
NO_BASE = "1" * 40
WINDOW = 6  # the rules are pinned to the number in the README, not to the constant


def git(root, *args):
    cmd = ["git", "-C", root, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
    return subprocess.run([*cmd, *args], check=True, capture_output=True, text=True).stdout.strip()


def commit(root, files, message):
    for name, text in files.items():
        path = pathlib.Path(root, name)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    git(root, "add", "-A")
    git(root, "commit", "-q", "-m", message)
    return git(root, "rev-parse", "HEAD")


def block(prefix, count):
    return "".join(f"{prefix}_{n}(total)\n" for n in range(count))


class Repo(unittest.TestCase):
    def fresh(self, files=BASE):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        subprocess.run(["git", "init", "-q", "-b", "main", self.root], check=True)
        self.base_sha = commit(self.root, files, "base")

    def measure(self, files):
        self.fresh(files)
        return slopgate.measure(self.root)

    def ci(self, base, event="pull_request"):
        summary = os.path.join(self.root, ".git", "summary")
        env = {**os.environ, "SLOPGATE_BASE": base, "GITHUB_EVENT_NAME": event, "GITHUB_STEP_SUMMARY": summary}
        script = str(HERE / "slopgate.py")
        return subprocess.run([sys.executable, script, "ci"], cwd=self.root, env=env, capture_output=True, text=True)


class GateEval(Repo):
    def setUp(self):
        self.fresh()
        self.base = slopgate.measure(self.root)

    def worse(self, files):
        commit(self.root, files, "change")
        head = slopgate.measure(self.root)
        return [m for m in slopgate.GATED if len(head[m]) > len(self.base[m])], head

    def test_each_slop_class_is_caught_by_exactly_one_metric(self):
        for name, (files, metric) in SLOP.items():
            with self.subTest(name):
                self.setUp()
                worse, head = self.worse(files)
                self.assertEqual(worse, [metric])
                report, ok = slopgate.compare(self.base, head, set())
                self.assertFalse(ok)
                self.assertIn("FAIL", report)
                self.assertTrue(slopgate.compare(self.base, head, {metric})[1])

    def test_ablation_each_slop_class_passes_once_its_metric_is_off(self):
        self.assertEqual(sorted(metric for _, metric in SLOP.values()), sorted(slopgate.GATED))
        for name, (files, metric) in SLOP.items():
            with self.subTest(name):
                self.setUp()
                _, head = self.worse(files)
                others = tuple(m for m in slopgate.GATED if m != metric)
                self.assertTrue(slopgate.compare(self.base, head, set(), gated=others)[1])

    def test_ordinary_work_passes(self):
        for name, files in CLEAN.items():
            with self.subTest(name):
                self.setUp()
                worse, head = self.worse(files)
                self.assertEqual(worse, [])
                self.assertTrue(slopgate.compare(self.base, head, set())[1])

    def test_report_says_improved_and_lists_new_items(self):
        _, head = self.worse(SLOP["todo"][0])
        report, _ = slopgate.compare(head, self.base, set())
        self.assertIn("| todo_markers | 1 | 0 | -1 | improved |", report)
        report, _ = slopgate.compare(self.base, head, {"todo_markers"})
        self.assertIn("allowed by trailer", report)
        self.assertIn("- `todo_markers` app.py: # TODO: handle errors", report)

    def test_cli(self):
        script = str(HERE / "slopgate.py")
        out = subprocess.run([sys.executable, script, "measure", self.root], capture_output=True, text=True)
        self.assertEqual(sorted(json.loads(out.stdout)), sorted(slopgate.GATED))
        for args in ([], ["measure", "a", "b"], ["ci", "x"]):
            self.assertEqual(subprocess.run([sys.executable, script, *args], capture_output=True).returncode, 64)


class Actions(Repo):
    WORKFLOW = "jobs:\n  a:\n    steps:\n      - uses: actions/checkout@abc\n"

    def worse(self, files):
        base = self.measure({**BASE, ".github/workflows/ci.yml": self.WORKFLOW})
        commit(self.root, files, "change")
        head = slopgate.measure(self.root)
        return sorted(set(head["dependencies"]) - set(base["dependencies"]))

    def test_an_action_reused_in_a_second_workflow_is_not_new(self):
        self.assertEqual(self.worse({".github/workflows/release.yml": self.WORKFLOW}), [])

    def test_an_action_that_no_workflow_used_is_new(self):
        other = self.WORKFLOW.replace("actions/checkout", "sigstore/cosign-installer")
        self.assertEqual(self.worse({".github/workflows/release.yml": other}), ["action:sigstore/cosign-installer"])


class Suppressions(unittest.TestCase):
    def test_forms(self):
        for text in (
            "import os  # noqa: F401", "# flake8: noqa", "# ruff: noqa", "//nolint", "// nolint:errcheck",
            "# type: ignore[x]", "# pylint: disable=x", "// eslint-disable-next-line", "// @ts-ignore",
            "// @ts-expect-error", "// @ts-nocheck", "# shellcheck disable=SC2086", "# shellcheck  disable=SC2086",
            "# zizmor: ignore[x]", "x = 1  # nosec", "# nosemgrep", "# pragma: no cover", "//lint:ignore SA1019 old",
            "//lint:file-ignore SA1019 old", "# pyright: ignore", "# pyre-ignore", "// biome-ignore lint: x",
            "/* istanbul ignore next */", "// NOSONAR", "# fmt: off",
        ):
            self.assertTrue(slopgate.SUPPRESSION.search(text), text)
        for text in ("# shellcheck source=x.sh", "x = no_cover", "# nothing to see"):
            self.assertFalse(slopgate.SUPPRESSION.search(text), text)

    def test_todo_markers(self):
        for word in ("TODO", "FIXME", "XXX", "HACK"):
            self.assertTrue(slopgate.TODO.search(f"# {word}: x"))
        self.assertFalse(slopgate.TODO.search("# TODOS and hackers"))
        self.assertFalse(slopgate.TODO.search("# MYTODO"))


class FilesRead(Repo):
    def test_what_is_skipped(self):
        todo = "# TODO\n"
        files = {
            "real.py": todo, "vendor/x.py": todo, "dist/y.js": todo, "node_modules/z.js": todo,
            "third_party/t.py": todo, "app.min.js": todo, "package-lock.json": todo, "go.sum": todo, "a.lock": todo,
            "notes.rs": todo, "README.md": todo, "gone.py": todo, "q\n::error::x.py": todo, "big.py": todo * 200000,
        }
        self.fresh(files)
        os.symlink("real.py", os.path.join(self.root, "link.py"))
        pathlib.Path(self.root, "gone.py").unlink()
        pathlib.Path(self.root, "bin.py").write_bytes(b"\xff\xfe# TODO\n")
        git(self.root, "add", "link.py", "bin.py")  # gone.py stays in the index but not on disk
        self.assertEqual(slopgate.measure(self.root)["todo_markers"], ["real.py: # TODO"])

    def test_every_listed_suffix_is_read(self):
        suffixes = sorted(slopgate.SOURCE | slopgate.CONFIG)
        found = self.measure({f"f{suffix}": "# TODO\n" for suffix in suffixes})["todo_markers"]
        self.assertEqual(len(found), len(suffixes))

    def test_tests_count_todos_and_nothing_else(self):
        names = [
            "tests/a.py", "test/b.py", "testdata/c.py", "testutil/d.py", "fixtures/e.py", "mocks/f.py", "__tests__/g.py",
            "test_h.py", "test-i.sh", "conftest.py", "noxfile.py", "j_test.go", "k.test.js", "l.spec.ts", "m-test.py",
        ]
        head = self.measure({name: f"def orphan_{n}():\n    pass\n# TODO\n" for n, name in enumerate(names)})
        self.assertEqual(len(head["todo_markers"]), len(names))
        self.assertEqual(head["orphan_definitions"], [])

    def test_a_shebang_makes_an_extensionless_file_code(self):
        script = "foo() {\n  echo\n}\n"
        head = self.measure({"deploy": "#!/bin/sh\n" + script, "plain": script.replace("foo", "bar")})
        self.assertEqual(head["orphan_definitions"], ["deploy: foo"])


class Orphans(Repo):
    def test_definitions(self):
        head = self.measure({
            "a.py": "def orphan_py():\n    pass\n\nasync def orphan_async():\n    pass\n\nclass OrphanCls:\n    pass\n",
            "b.go": "func orphanGo() {}\nfunc (s *S) OrphanMethod() {}\n",
            "c.js": "function orphanJs() {}\nexport async function orphanExport() {}\n",
            "d.sh": "orphan_sh() {\n  echo\n}\nfunction orphan_fn {\n  echo\n}\n",
            "lib.py": "def only_tested():\n    pass\n",
            "tests/test_lib.py": "from lib import only_tested\n\n\ndef test_it():\n    only_tested()\n",
            "e.py": "def used():\n    pass\n\nused()\n",
            "f.py": "def main():\n    pass\n",
        })
        self.assertEqual(head["orphan_definitions"], [
            "a.py: OrphanCls", "a.py: orphan_async", "a.py: orphan_py", "b.go: OrphanMethod", "b.go: orphanGo",
            "c.js: orphanExport", "c.js: orphanJs", "d.sh: orphan_fn", "d.sh: orphan_sh", "lib.py: only_tested",
        ])

    def test_decorated_definitions_are_called_by_a_framework(self):
        text = '@app.route("/")\ndef index():\n    pass\n\n@decorator\n@other\nclass Held:\n    @property\n    def prop(self):\n        pass\n\ndef bare():\n    pass\n'
        self.assertEqual(self.measure({"app.py": text})["orphan_definitions"], ["app.py: bare"])
        # the line before the first one is the last line, which must not count as its decorator
        self.assertEqual(self.measure({"app.py": "def first():\n    pass\n@last"})["orphan_definitions"], ["app.py: first"])

    def test_names_called_by_a_runtime(self):
        for name in (
            "main", "init", "__init__", "TestX", "BenchmarkX", "ExampleX", "FuzzX", "test_x", "setUpClass", "tearDown",
            "do_GET", "String", "Error", "Unwrap", "Is", "As", "Len", "Less", "Swap", "Read", "Write", "Close",
            "ServeHTTP", "MarshalJSON", "UnmarshalJSON", "MarshalText", "UnmarshalText",
        ):
            self.assertTrue(slopgate.CALLED_BY_RUNTIME.match(name), name)
        self.assertFalse(slopgate.CALLED_BY_RUNTIME.match("helper"))


class Duplicates(Repo):
    def test_a_block_counts_from_the_window_size(self):
        for size, expected in ((WINDOW - 1, 0), (WINDOW, 2 * WINDOW)):
            with self.subTest(size):
                head = self.measure({
                    "a.py": "a_head()\n" + block("same", size) + "a_tail()\n",
                    "b.py": "b_head()\n" + block("same", size) + "b_tail()\n",
                })
                self.assertEqual(len(head["duplicate_lines"]), expected)

    def test_a_file_does_not_duplicate_itself_but_a_copy_in_it_counts(self):
        self.assertEqual(self.measure({"a.py": "x()\n" * (2 * WINDOW - 1)})["duplicate_lines"], [])
        copy = block("same", WINDOW)
        self.assertEqual(len(self.measure({"a.py": copy + copy})["duplicate_lines"]), 2 * WINDOW)
        self.assertEqual(len(self.measure({"a.py": copy + "gap()\n" + copy})["duplicate_lines"]), 2 * WINDOW)

    def test_a_copy_with_other_indentation_is_still_a_copy(self):
        head = self.measure({"a.py": block("    same", WINDOW), "b.py": block("        same", WINDOW)})
        self.assertEqual(len(head["duplicate_lines"]), 2 * WINDOW)

    def test_imports_comments_and_brackets_carry_no_logic(self):
        text = "import os\n" * 8 + "# note\n" * 8 + "}\n" * 8 + '"text",\n' * 8
        self.assertEqual(self.measure({"a.py": text, "b.py": text})["duplicate_lines"], [])


class Manifests(Repo):
    GO_MOD = """module x

go 1.22

require github.com/a/a v1.0.0
require github.com/b/b v1.0.0 // pinned for CVE-2024-1
require github.com/c/c v1.0.0 // indirect

require (
	github.com/d/d v1.0.0
	github.com/e/e v1.0.0 // security fix
	github.com/f/f v1.0.0 // indirect
)

tool (
	golang.org/x/tools/cmd/stringer
	example.com/other/tool
)

retract (
	v1.0.0
	v1.0.1
)

exclude (
	github.com/z/z v1.0.0
)

replace (
	github.com/d/d => ../d
)
replace github.com/e/e => ../e
"""
    REQUIREMENTS = """requests==2.0 \\
    --hash=sha256:abc
git+https://github.com/x/y.git#egg=y
https://example.com/foo-1.0.whl
-e .
-r other.txt
--index-url https://example.com
Flask_Cors==1
flask.cors==1
7zip==1
pkg ; python_version<"3.8"
extra[security]>=2
named @ https://example.com/named.whl
# comment
    # via requests
"""

    def deps(self, name, text):
        return sorted(slopgate.dependencies(name, text.splitlines()))

    def test_go_mod(self):
        self.assertEqual(
            self.deps("go.mod", self.GO_MOD),
            ["go:github.com/a/a", "go:github.com/b/b", "go:github.com/d/d", "go:github.com/e/e"],
        )

    def test_go_mod_odd_lines(self):
        self.assertEqual(self.deps("go.mod", "require\n"), [])
        self.assertEqual(self.deps("go.mod", "require ( // direct\n\tfoo v1\n)\n"), ["go:foo"])

    def test_requirements(self):
        expected = ["pip:7zip", "pip:extra", "pip:flask-cors", "pip:named", "pip:pkg", "pip:requests"]
        for name in (
            "requirements.txt", "requirements-dev.txt", "dev-requirements.txt", "requirements/dev.txt", "requirements.in",
            "requirements-dev.in", "constraints.txt", "constraints-3.12.txt", "sub/requirements.txt",
        ):
            self.assertEqual(self.deps(name, self.REQUIREMENTS), expected, name)
        for name in ("setup.txt", "requirements.md", "requirements/readme.md", "notes/requirements.yml"):
            self.assertEqual(self.deps(name, self.REQUIREMENTS), [], name)

    def test_pyproject(self):
        text = """[project]
dependencies = ["a>=1", "B_b==2", "c[extra]>=3", "d @ https://example.com/d.whl"]
[project.optional-dependencies]
docs = ["e"]
[dependency-groups]
dev = ["f", {include-group = "docs"}]
[build-system]
requires = ["setuptools>=61"]
[tool.poetry.dependencies]
poetry-only = "1"
"""
        expected = ["pip:a", "pip:b-b", "pip:c", "pip:d", "pip:e", "pip:f", "pip:setuptools"]
        self.assertEqual(self.deps("pyproject.toml", text), expected)

    def test_package_json(self):
        text = json.dumps({
            "dependencies": {"a": "1"}, "devDependencies": {"b": "1"}, "peerDependencies": {"c": "1"},
            "optionalDependencies": {"d": "1"}, "scripts": {"e": "x"},
        })
        self.assertEqual(self.deps("package.json", text), ["npm:a", "npm:b", "npm:c", "npm:d"])

    def test_workflow_actions(self):
        text = """jobs:
  x:
    steps:
      - uses: "actions/checkout@abc"
      - uses: 'actions/cache@abc'
      - uses: actions/setup-go@abc # v5
      - uses: ./local
      - uses: ../other
      - uses: docker://alpine:3
      - run: echo "uses: fake/action@x"
  y:
    uses: org/reusable/.github/workflows/z.yml@v1
"""
        expected = ["action:actions/cache", "action:actions/checkout", "action:actions/setup-go", "action:org/reusable/.github/workflows/z.yml"]
        for name in (".github/workflows/a.yml", "action.yml", ".github/actions/x/action.yaml"):
            self.assertEqual(self.deps(name, text), expected, name)
        self.assertEqual(self.deps("config.yml", text), [])

    def test_a_manifest_that_does_not_parse_declares_nothing(self):
        for name, text in (
            ("package.json", "{bad"), ("package.json", "[]"), ("package.json", '{"dependencies": null}'),
            ("package.json", '{"dependencies": {"a": 1}, "devDependencies": 7}'),
            ("pyproject.toml", "[project"), ("pyproject.toml", "project = 1"),
        ):
            self.assertEqual(self.deps(name, text), [], text)

    def test_a_byte_order_mark_is_ignored(self):
        head = self.measure({"package.json": '\ufeff{"dependencies": {"a": "1"}}'})
        self.assertEqual(head["dependencies"], ["package.json: npm:a"])

    def test_items_are_keyed_by_manifest_and_tests_declare_none(self):
        head = self.measure({
            "a/requirements.txt": "requests\nrequests\n", "b/requirements.txt": "requests\n",
            "tests/requirements.txt": "left-pad\n", "testdata/package.json": "{bad", "tests/fixtures/go.mod": "require x v1\n",
        })
        self.assertEqual(head["dependencies"], ["a/requirements.txt: pip:requests", "b/requirements.txt: pip:requests"])

    def test_a_broken_base_manifest_does_not_block_the_fix(self):
        self.fresh({"package.json": "{bad", "a.py": "x = 1\n"})
        commit(self.root, {"package.json": "{}"}, "fix")
        self.assertEqual(self.ci(self.base_sha).returncode, 0)


class Pipeline(Repo):
    def test_ci_fails_a_pull_request_that_adds_slop(self):
        self.fresh()
        commit(self.root, SLOP["todo"][0], "change")
        result = self.ci(self.base_sha)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("`todo_markers` app.py: # TODO: handle errors", result.stdout)
        self.assertIn("## slopgate", pathlib.Path(self.root, ".git", "summary").read_text(encoding="utf-8"))

    def test_trailers(self):
        cases = {
            "Slopgate-Allow: todo_markers tracked in the issue list": 0,
            "Slopgate-Allow: dependencies wrong metric": 1,
            "Slopgate-Allow: duplicate_lines, todo_markers both of them": 0,
            "Slopgate-Allow: duplicate_lines,todo_markers": 0,
            "Slopgate-Allow: TODO_Markers shouting": 0,
            "slopgate-allow: todo_markers lower case key": 0,
            "Slopgate-Allow: dependencies the todo_markers reason is not a metric list": 1,
            "Slopgate-Allow: because todo_markers": 1,
            "Slopgate-Allow:": 1,
            "Fixes: todo_markers": 1,
        }
        for trailer, code in cases.items():
            with self.subTest(trailer):
                self.fresh()
                commit(self.root, SLOP["todo"][0], f"change\n\n{trailer}")
                commit(self.root, {"note.py": "pass\n"}, "more")
                self.assertEqual(self.ci(self.base_sha).returncode, code)

    def test_a_pull_request_without_a_base_fails_and_a_push_reports(self):
        self.fresh()
        commit(self.root, SLOP["todo"][0], "change")
        for event in ("pull_request", "merge_group"):
            result = self.ci("", event)
            self.assertEqual(result.returncode, 2)
            self.assertIn("no base commit", result.stderr)
        self.assertEqual(self.ci("", "push").returncode, 0)

    def test_a_missing_base_commit_says_what_to_do(self):
        self.fresh()
        commit(self.root, {"note.py": "pass\n"}, "change")
        result = self.ci(NO_BASE)
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stderr.strip(), f"slopgate: base commit {NO_BASE} is missing; fetch-depth: 0 is needed")

    def merge(self, pull_request, main_commits):
        """Check out the merge commit of a pull request after the base branch moved on."""
        self.fresh()
        git(self.root, "checkout", "-q", "-b", "pr")
        commit(self.root, *pull_request)
        git(self.root, "checkout", "-q", "main")
        for files, message in main_commits:
            commit(self.root, files, message)
        git(self.root, "checkout", "-q", "-b", "merge")
        git(self.root, "merge", "-q", "--no-ff", "pr", "-m", "Merge pr")

    def test_the_first_parent_of_a_merge_commit_is_the_base(self):
        self.merge(({"w.py": "w = 1\n"}, "clean"), [({"app.py": BASE["app.py"] + "# TODO from main\n"}, "main moved")])
        self.assertEqual(self.ci(self.base_sha).returncode, 0)  # the payload base is stale
        self.assertEqual(self.ci(git(self.root, "rev-parse", "HEAD^1")).returncode, 0)

    def test_trailers_come_from_the_pull_request_and_not_from_the_base_branch(self):
        requirements = {"requirements.txt": "requests==2.0\nleft-pad==1.0\n"}
        self.merge((requirements, "adds a dependency"), [({"note.py": "pass\n"}, "main\n\nSlopgate-Allow: dependencies on main")])
        self.assertEqual(self.ci(self.base_sha).returncode, 1)
        self.merge((requirements, "adds one\n\nSlopgate-Allow: dependencies needed"), [])
        self.assertEqual(self.ci(self.base_sha).returncode, 0)


class Replay(Repo):
    def test_replay_lists_what_each_commit_made_worse(self):
        self.fresh()
        commit(self.root, SLOP["todo"][0], "add a todo")
        script = str(HERE / "replay.py")
        out = subprocess.run([sys.executable, script, self.root], check=True, capture_output=True, text=True).stdout
        row = json.loads(out)
        self.assertEqual((row["subject"], row["worse"], row["better"]), ("add a todo", {"todo_markers": 1}, {}))


if __name__ == "__main__":
    unittest.main()
