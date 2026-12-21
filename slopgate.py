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

SOURCE = {".go", ".py", ".sh", ".bash", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx"}
CONFIG = {".yml", ".yaml", ".service", ".timer", ".toml", ".json", ".html", ".css", ".in", ".example", ".mod", ".txt", ""}
SKIP = re.compile(r"(^|/)(vendor|node_modules|third_party|dist)/|\.min\.|(^|/)(go\.sum|package-lock\.json|[^/]*\.lock)$")
CONTROL = re.compile(r"[\x00-\x1f\x7f]")  # a name with one could forge a workflow command in the log
TEST = re.compile(
    r"(^|/)(tests?|testdata|testutil|fixtures|mocks|__tests__)/|(^|/)(test[_-][^/]*|conftest\.py|noxfile\.py)$"
    r"|[_.-](test|spec)\.[a-z]+$"
)
SUPPRESSION = re.compile(
    r"shellcheck\s+disable=|//\s*nolint|#\s*(\w+:\s*)?noqa|type:\s*ignore|pylint:\s*disable|eslint-disable"
    r"|@ts-(ignore|expect-error|nocheck)|zizmor:\s*ignore|#\s*nosec|nosemgrep|pragma:\s*no cover"
    r"|//\s*lint:(file-)?ignore|pyright:\s*ignore|pyre-ignore|biome-ignore|istanbul\s+ignore|NOSONAR|#\s*fmt:\s*off"
)
TODO = re.compile(r"\b(TODO|FIXME|XXX|HACK)\b")
DEFINITION = re.compile(
    r"^\s*(?:func\s+(?:\([^)]*\)\s*)?|(?:async\s+)?def\s+|class\s+|(?:export\s+)?(?:async\s+)?function\s+)([A-Za-z_]\w*)"
    r"|^([A-Za-z_]\w*)\s*\(\)\s*\{"
)
# Names that a runtime, a framework or a test runner calls, so no caller is in the repository.
CALLED_BY_RUNTIME = re.compile(
    r"^(main|init|__\w+__|(Test|Benchmark|Example|Fuzz)\w*|test_\w*|setUp\w*|tearDown\w*|do_[A-Z]+"
    r"|String|Error|Unwrap|Is|As|Len|Less|Swap|Read|Write|Close|ServeHTTP|(Unm|M)arshal(JSON|Text))$"
)
# Lines that carry no logic of their own: comments, imports, lone strings and lone brackets.
NOT_LOGIC = re.compile(r"^(#|//|/\*|\*|import\b|from\b|package\b|use\b|\"[^\"]*\",?$|'[^']*',?$|[^A-Za-z0-9]*$)")
ACTION = re.compile(r"^\s*-?\s*uses:\s*[\"']?([^@\s\"']+)@")
# A requirement name; a URL or a VCS line ("git+https://", "https://") is not one.
REQUIREMENT = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*(?![A-Za-z0-9._+:/-])")
REQUIREMENTS_FILE = re.compile(r"(requirements|constraints)[^/]*\.(txt|in)$|(^|/)requirements/[^/]+\.(txt|in)$")
NPM_KEYS = ("dependencies", "devDependencies", "peerDependencies", "optionalDependencies")
WORD = re.compile(r"[A-Za-z_]\w*")


def tracked(root):
    """Yield (path, kind, lines) for each tracked text file worth reading."""
    names = subprocess.run(
        ["git", "-C", root, "ls-files", "-z"], check=True, capture_output=True, text=True
    ).stdout.split("\0")
    for name in filter(None, names):
        if CONTROL.search(name) or SKIP.search(name):
            continue
        path = pathlib.Path(root, name)
        suffix = path.suffix.lower()
        if path.is_symlink() or not path.is_file() or path.stat().st_size > 1 << 20:
            continue
        try:
            lines = path.read_text(encoding="utf-8-sig").splitlines()
        except UnicodeDecodeError:
            continue
        if suffix == "" and lines[:1] and lines[0].startswith("#!"):
            suffix = ".sh"
        if TEST.search(name):
            kind = "test"
        elif suffix in SOURCE:
            kind = "code"
        elif suffix in CONFIG:
            kind = "config"
        else:
            continue
        yield name, kind, lines


def pip(spec):
    """Return the normalised (PEP 503) name that a requirement line names, as a list of 0 or 1."""
    match = REQUIREMENT.match(spec.strip())
    return ["pip:" + re.sub(r"[-_.]+", "-", match.group()).lower()] if match else []


def go_requires(lines):
    """Yield the modules of the direct requirements; tool, retract, exclude and replace blocks are skipped."""
    block = None
    for line in lines:
        words = line.partition("//")[0].split()
        direct = not re.search(r"//\s*indirect", line)
        if not words:
            continue
        if block is None:
            if words[-1] == "(":
                block = words[0]
            elif words[0] == "require" and len(words) > 1 and direct:
                yield words[1]
        elif words[0] == ")":
            block = None
        elif block == "require" and direct:
            yield words[0]


def dependencies(name, lines):
    """Return the direct dependencies that one manifest declares; a manifest that does not parse declares none."""
    base = os.path.basename(name)
    text = "\n".join(lines)
    try:
        if base == "go.mod":
            return {"go:" + module for module in go_requires(lines)}
        if base == "package.json":
            data = json.loads(text)
            return {"npm:" + dep for key in NPM_KEYS for dep in data.get(key, {})}
        if base == "pyproject.toml":
            data = tomllib.loads(text)
            project = data.get("project", {})
            groups = [
                project.get("dependencies", []),
                *project.get("optional-dependencies", {}).values(),
                *data.get("dependency-groups", {}).values(),
                data.get("build-system", {}).get("requires", []),
            ]
            return {dep for group in groups for spec in group if isinstance(spec, str) for dep in pip(spec)}
        if REQUIREMENTS_FILE.search(name):
            return {dep for line in lines for dep in pip(line)}
    except (ValueError, TypeError, AttributeError):
        return set()
    if "/workflows/" in "/" + name or base in ("action.yml", "action.yaml"):
        return {"action:" + m.group(1) for line in lines if (m := ACTION.match(line))}
    return set()


def measure(root):
    """Return {metric: sorted list of items}."""
    items = {metric: [] for metric in GATED}
    logic = {}  # code file -> [(line number, stripped line)] without comments and imports
    defined = []  # (name, file)
    uses = collections.Counter()  # how often each word occurs outside tests and docs
    deps = set()
    for name, kind, lines in tracked(root):
        if kind != "test":
            # An action is one dependency however many workflows use it.
            # A package counts once for each manifest that names it.
            deps.update(dep if dep.startswith("action:") else f"{name}: {dep}" for dep in dependencies(name, lines))
        for line in lines:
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
            logic[name] = [(number, text) for number, line in enumerate(lines, 1) if (text := line.strip()) and not NOT_LOGIC.match(text)]
            for number, line in enumerate(lines):
                decorated = number and lines[number - 1].lstrip().startswith("@")  # a framework registers it
                if (match := DEFINITION.match(line)) and not decorated:
                    defined.append((match.group(1) or match.group(2), name))
    items["dependencies"] = list(deps)
    items["orphan_definitions"] = [
        f"{name}: {symbol}" for symbol, name in defined if uses[symbol] == 1 and not CALLED_BY_RUNTIME.match(symbol)
    ]
    seen = collections.defaultdict(list)
    for name, rows in logic.items():
        for start in range(len(rows) - WINDOW + 1):
            seen[tuple(text for _, text in rows[start : start + WINDOW])].append((name, start))
    duplicated = set()
    for places in seen.values():
        starts = [start for _, start in places]
        for name, start in places:
            # The same block in two files counts; in one file only when the copies do not overlap.
            if len({n for n, _ in places}) > 1 or start - min(starts) >= WINDOW or max(starts) - start >= WINDOW:
                duplicated.update((name, start + offset) for offset in range(WINDOW))
    items["duplicate_lines"] = [f"{name}: {logic[name][index][1]}" for name, index in duplicated]
    return {metric: sorted(found) for metric, found in items.items()}


def compare(base, head, allowed, gated=GATED):
    """Return (markdown report, whether the change may merge)."""
    rows, added, ok = [], [], True
    for metric in gated:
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
    report = ["| metric | base | head | change | verdict |", "| --- | --- | --- | --- | --- |", *rows]
    if added:
        report += ["", "New items:", *added]
    if not ok:
        report += ["", "Remove the new items, or add a `Slopgate-Allow: <metric>` trailer with the reason to a commit."]
    return "\n".join(report) + "\n", ok


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def ci():
    """Gate a pull request against its base; on a push only report."""
    base_sha = os.environ.get("SLOPGATE_BASE", "")
    event = os.environ.get("GITHUB_EVENT_NAME", "")
    if not base_sha and event in ("pull_request", "merge_group"):
        print(f"slopgate: the {event} event gave no base commit, so there is nothing to compare with", file=sys.stderr)
        return 2
    head = measure(".")
    if not base_sha:
        report, ok = compare(head, head, set())
    else:
        # On the merge commit of a pull request the payload base can be stale; the first parent is the real base.
        parents = git("rev-list", "--parents", "-n1", "HEAD").split()[1:]
        span = f"{base_sha}..HEAD"
        if len(parents) == 2:
            base_sha, span = parents[0], f"{parents[0]}..{parents[1]}"
        try:
            git("cat-file", "-e", f"{base_sha}^{{commit}}")
        except subprocess.CalledProcessError:
            print(f"slopgate: base commit {base_sha} is missing; fetch-depth: 0 is needed", file=sys.stderr)
            return 2
        with tempfile.TemporaryDirectory() as tmp:
            git("worktree", "add", "--detach", tmp, base_sha)
            try:
                base = measure(tmp)
            finally:
                git("worktree", "remove", "--force", tmp)
        allowed = set()
        for line in git("log", "--format=%(trailers:key=Slopgate-Allow,valueonly)", span).splitlines():
            for word in re.split(r"[,\s]+", line.strip().lower()):  # the metrics come first, then the reason
                if word not in GATED:
                    break
                allowed.add(word)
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
