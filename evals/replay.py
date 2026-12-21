#!/usr/bin/env python3
"""Replay the gate over the history of a repository.

    replay.py CLONE [COUNT]

Measures the last COUNT first-parent commits of CLONE (default 40) and prints
one JSON line for each commit: the author, the subject and the metrics that
the commit made worse. Use it to see how often the gate would have stopped
real work before a threshold or a metric changes.
"""

import json
import pathlib
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent))
import slopgate  # noqa: E402  (the path above must come first)


def git(clone, *args):
    return subprocess.run(["git", "-C", clone, *args], check=True, capture_output=True, text=True).stdout


def main(clone, count=40):
    log = git(clone, "log", "--first-parent", f"-{count + 1}", "--format=%H%x09%an%x09%s").splitlines()
    measured = []
    with tempfile.TemporaryDirectory() as tmp:
        git(clone, "worktree", "add", "--detach", tmp, "HEAD")
        try:
            for line in reversed(log):
                sha, author, subject = line.split("\t", 2)
                git(tmp, "checkout", "--quiet", "--detach", sha)
                measured.append((author, subject, slopgate.measure(tmp)))
        finally:
            git(clone, "worktree", "remove", "--force", tmp)
    for (_, _, base), (author, subject, head) in zip(measured, measured[1:]):
        worse = {m: len(head[m]) - len(base[m]) for m in slopgate.GATED if len(head[m]) > len(base[m])}
        better = {m: len(head[m]) - len(base[m]) for m in slopgate.GATED if len(head[m]) < len(base[m])}
        print(json.dumps({"author": author, "subject": subject, "worse": worse, "better": better}))


if __name__ == "__main__":
    main(sys.argv[1], *map(int, sys.argv[2:3]))
