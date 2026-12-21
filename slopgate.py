#!/usr/bin/env python3
"""slopgate: measure slop in a git checkout and refuse a change that adds more.

Every metric is a list of items, and lower is better. A pull request is
compared with its base, so a repository needs no stored budget: each merge
becomes the next baseline, and the count can only go down unless a commit in
the pull request carries a `Slopgate-Allow: <metric>` trailer.

    slopgate.py measure [DIR]      print the metrics of DIR as JSON
    slopgate.py ci                 in GitHub Actions: gate a pull request
"""

import collections
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import tomllib

GATED = ("suppressions", "todo_markers", "dependencies", "duplicate_lines", "orphan_definitions")
WINDOW = 6  # A block of this many identical lines in two places is a duplicate.

SOURCE = {".go", ".py", ".sh", ".bash", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".c", ".h", ".ps1"}
CONFIG = {".yml", ".yaml", ".service", ".timer", ".toml", ".json", ".html", ".css", ".in", ".example", ".mod", ".txt", ""}
SKIP = re.compile(r"(^|/)(vendor|node_modules|third_party|dist)/|\.min\.|(^|/)(go\.sum|package-lock\.json|[^/]*\.lock)$")
TEST = re.compile(
    r"(^|/)(tests?|testdata|fixtures|mocks|__tests__)/|(^|/)test[_-][^/]*$|[_.-](test|spec)\.[a-z]+$"
)
SUPPRESSION = re.compile(
    r"shellcheck disable=|//\s*nolint|#\s*noqa|type:\s*ignore|pylint:\s*disable|eslint-disable"
    r"|@ts-(ignore|expect-error)|zizmor:\s*ignore|#\s*nosec|nosemgrep|pragma:\s*no cover"
)
TODO = re.compile(r"\b(TODO|FIXME|XXX|HACK)\b")
DEFINITION = re.compile(
    r"^\s*(?:func\s+(?:\([^)]*\)\s*)?|(?:async\s+)?def\s+|class\s+|(?:export\s+)?(?:async\s+)?function\s+)([A-Za-z_]\w*)"
    r"|^([A-Za-z_]\w*)\s*\(\)\s*\{"
)
# Names that a runtime, a framework or a test runner calls, so no caller is in the repository.
CALLED_BY_RUNTIME = re.compile(
    r"^(main|init|__\w+__|(Test|Benchmark|Example|Fuzz)\w*|test_\w*|setUp\w*|tearDown\w*|do_[A-Z]+"
    r"|String|Error|Unwrap|Is|As|Len|Less|Swap|Read|Write|Close|ServeHTTP|(Un)?Marshal(JSON|Text))$"
)
# Lines that carry no logic of their own: comments, imports, lone strings and lone brackets.
NOT_LOGIC = re.compile(r"^(#|//|/\*|\*|import\b|from\b|package\b|use\b|\"[^\"]*\",?$|'[^']*',?$|[^A-Za-z0-9]*$)")
ACTION = re.compile(r"^\s*-?\s*uses:\s*([^@\s]+)@")
WORD = re.compile(r"[A-Za-z_]\w*")


def tracked(root):
    """Yield (path, kind, lines) for each tracked text file worth reading."""
    names = subprocess.run(
        ["git", "-C", root, "ls-files", "-z"], check=True, capture_output=True, text=True
    ).stdout.split("\0")
    for name in filter(None, names):
        path = pathlib.Path(root, name)
        suffix = path.suffix.lower()
        if SKIP.search(name) or path.is_symlink() or not path.is_file() or path.stat().st_size > 1 << 20:
            continue
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except UnicodeDecodeError:
            continue
        if suffix == "" and lines[:1] and lines[0].startswith("#!"):
            suffix = ".sh"
        if suffix == ".md":
            kind = "docs"
        elif TEST.search(name):
            kind = "test"
        elif suffix in SOURCE:
            kind = "code"
        elif suffix in CONFIG:
            kind = "config"
        else:
            continue
        yield name, kind, lines


def dependencies(name, lines):
    """Return the direct dependencies that one manifest declares."""
    base = os.path.basename(name)
    text = "\n".join(lines)
    if base == "go.mod":
        block = re.findall(r"^require\s+(\S+)\s+\S+\s*$|^\t(\S+)\s+\S+\s*$", text, re.M)
        return ["go:" + (a or b) for a, b in block]
    if base == "package.json":
        data = json.loads(text)
        return ["npm:" + dep for key in ("dependencies", "devDependencies") for dep in data.get(key, {})]
    if base == "pyproject.toml":
        project = tomllib.loads(text).get("project", {})
        groups = [project.get("dependencies", []), *project.get("optional-dependencies", {}).values()]
        return ["pip:" + re.split(r"[\s<>=!~;\[]", dep, maxsplit=1)[0].lower() for group in groups for dep in group]
    if re.search(r"requirements[^/]*\.txt$", base):
        found = re.findall(r"^([A-Za-z0-9][A-Za-z0-9._-]*)", text, re.M)
        return ["pip:" + dep.lower() for dep in found]
    if "/workflows/" in "/" + name or base in ("action.yml", "action.yaml"):
        return ["action:" + m.group(1) for line in lines if (m := ACTION.match(line)) and not m.group(1).startswith(".")]
    return []


def measure(root):
    """Return {metric: sorted list of items} plus line counts under "sizes"."""
    items = {metric: [] for metric in GATED}
    sizes = collections.Counter()
    logic = {}  # code file -> [(line number, stripped line)] without comments and imports
    defined = []  # (name, file, line number)
    uses = collections.Counter()  # how often each word occurs outside tests and docs
    deps = set()
    for name, kind, lines in tracked(root):
        sizes[kind] += sum(1 for line in lines if line.strip())
        deps.update(dependencies(name, lines))
        if kind == "docs":
            continue
        for number, line in enumerate(lines, 1):
            where = f"{name}: {line.strip()}"
            if SUPPRESSION.search(line):
                items["suppressions"].append(where)
            if TODO.search(line):
                items["todo_markers"].append(where)
        if kind == "test":
            continue
        for line in lines:
            uses.update(WORD.findall(line))
        if kind == "code":
            logic[name] = [
                (number, text)
                for number, line in enumerate(lines, 1)
                if (text := line.strip()) and not NOT_LOGIC.match(text)
            ]
            for line in lines:
                if match := DEFINITION.match(line):
                    defined.append((match.group(1) or match.group(2), name))
    items["dependencies"] = list(deps)
    items["orphan_definitions"] = [
        f"{name}: {symbol}" for symbol, name in defined if uses[symbol] == 1 and not CALLED_BY_RUNTIME.match(symbol)
    ]
    seen = collections.defaultdict(list)
    for name, rows in logic.items():
        for start in range(len(rows) - WINDOW + 1):
            seen[tuple(text for _, text in rows[start : start + WINDOW])].append((name, start))
    duplicated = {
        (name, start + offset) for places in seen.values() if len(places) > 1 for name, start in places for offset in range(WINDOW)
    }
    items["duplicate_lines"] = [f"{name}: {logic[name][index][1]}" for name, index in duplicated]
    return {**{metric: sorted(found) for metric, found in items.items()}, "sizes": dict(sizes)}


def compare(base, head, allowed):
    """Return (markdown report, whether the change may merge)."""
    rows, added, ok = [], [], True
    for metric in GATED:
        new = collections.Counter(head[metric]) - collections.Counter(base[metric])
        before, after = len(base[metric]), len(head[metric])
        verdict = "ok"
        if after > before:
            verdict = "allowed by trailer" if metric in allowed else "FAIL"
            ok = ok and metric in allowed
            added += [f"- `{metric}` {item}" for item in sorted(new.elements())]
        elif after < before:
            verdict = "improved"
        rows.append(f"| {metric} | {before} | {after} | {after - before:+d} | {verdict} |")
    for kind in sorted(set(base["sizes"]) | set(head["sizes"])):
        before, after = base["sizes"].get(kind, 0), head["sizes"].get(kind, 0)
        rows.append(f"| {kind} lines | {before} | {after} | {after - before:+d} | not gated |")
    report = ["| metric | base | head | change | verdict |", "| --- | --- | --- | --- | --- |", *rows]
    if added:
        report += ["", "New items:", *added]
    if not ok:
        report += ["", "Remove the new items, or add a `Slopgate-Allow: <metric>` trailer with the reason to a commit."]
    return "\n".join(report) + "\n", ok


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def ci():
    """Gate a pull request against its base; on any other event only report."""
    head = measure(".")
    base_sha = os.environ.get("SLOPGATE_BASE", "")
    if not base_sha:
        report, ok = compare(head, head, set())
    else:
        with tempfile.TemporaryDirectory() as tmp:
            git("worktree", "add", "--detach", tmp, base_sha)
            try:
                base = measure(tmp)
            finally:
                git("worktree", "remove", "--force", tmp)
        trailers = git("log", "--format=%(trailers:key=Slopgate-Allow,valueonly)", f"{base_sha}..HEAD")
        allowed = {words[0] for line in trailers.splitlines() if (words := line.split())}
        report, ok = compare(base, head, allowed)
    print(report)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as out:
            out.write("## slopgate\n\n" + report)
    return 0 if ok else 1


def main(argv):
    if argv[1:2] == ["measure"] and len(argv) <= 3:
        json.dump(measure(argv[2] if len(argv) == 3 else "."), sys.stdout, indent=1)
        return 0
    if argv[1:] == ["ci"]:
        return ci()
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv))
