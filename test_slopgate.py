"""Evals for the gate: it must stop each class of slop and pass ordinary work.

Each slop case must be caught by exactly one metric. That is the ablation:
without that metric the case would pass, so every metric earns its place, and
a metric that no case needs must be deleted.
"""

import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

import slopgate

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


def commit(root, files, message):
    for name, text in files.items():
        path = pathlib.Path(root, name)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    git = ["git", "-C", root, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]
    subprocess.run([*git, "add", "-A"], check=True)
    subprocess.run([*git, "commit", "-q", "-m", message], check=True)
    return subprocess.run([*git, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()


class GateEval(unittest.TestCase):
    def setUp(self):
        self.fresh()

    def fresh(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        subprocess.run(["git", "init", "-q", "-b", "main", self.root], check=True)
        self.base_sha = commit(self.root, BASE, "base")
        self.base = slopgate.measure(self.root)

    def worse(self, files):
        commit(self.root, files, "change")
        head = slopgate.measure(self.root)
        return [m for m in slopgate.GATED if len(head[m]) > len(self.base[m])], head

    def test_each_slop_class_is_caught_by_exactly_one_metric(self):
        for name, (files, metric) in SLOP.items():
            with self.subTest(name):
                self.fresh()
                worse, head = self.worse(files)
                self.assertEqual(worse, [metric])
                report, ok = slopgate.compare(self.base, head, set())
                self.assertFalse(ok)
                self.assertIn("FAIL", report)
                self.assertTrue(slopgate.compare(self.base, head, {metric})[1])

    def test_every_metric_is_needed_by_a_case(self):
        self.assertEqual(sorted(metric for _, metric in SLOP.values()), sorted(slopgate.GATED))

    def test_ordinary_work_passes(self):
        for name, files in CLEAN.items():
            with self.subTest(name):
                self.fresh()
                worse, head = self.worse(files)
                self.assertEqual(worse, [])
                self.assertTrue(slopgate.compare(self.base, head, set())[1])

    def ci(self, base):
        env = {**os.environ, "SLOPGATE_BASE": base, "GITHUB_STEP_SUMMARY": os.path.join(self.root, ".git", "summary")}
        script = pathlib.Path(slopgate.__file__).resolve()
        return subprocess.run([sys.executable, str(script), "ci"], cwd=self.root, env=env, capture_output=True, text=True)

    def test_ci_fails_a_pull_request_that_adds_slop(self):
        commit(self.root, SLOP["todo"][0], "change")
        result = self.ci(self.base_sha)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("`todo_markers` app.py: # TODO: handle errors", result.stdout)
        self.assertIn("## slopgate", pathlib.Path(self.root, ".git", "summary").read_text(encoding="utf-8"))

    def test_ci_accepts_a_trailer_for_that_metric_only(self):
        commit(self.root, SLOP["todo"][0], "change\n\nSlopgate-Allow: dependencies wrong metric")
        self.assertEqual(self.ci(self.base_sha).returncode, 1)
        commit(self.root, {"note.py": "pass\n"}, "more\n\nSlopgate-Allow: todo_markers tracked in the issue list")
        self.assertEqual(self.ci(self.base_sha).returncode, 0)

    def test_ci_only_reports_without_a_base(self):
        commit(self.root, SLOP["todo"][0], "change")
        self.assertEqual(self.ci("").returncode, 0)


if __name__ == "__main__":
    unittest.main()
