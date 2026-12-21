# slopgate

`slopgate` measures slop in a git checkout and refuses a pull request that adds more.
It is one Python file with no dependency outside the standard library.

## What it measures

Each metric is a list of items. Fewer items is better.

| Metric | An item is |
| --- | --- |
| `suppressions` | A line that turns off a linter or a scanner, for example `# noqa`, `//nolint`, `shellcheck disable=`, `zizmor: ignore`. |
| `todo_markers` | A line outside the documentation with `TODO`, `FIXME`, `XXX` or `HACK`. |
| `dependencies` | A direct dependency, counted for each manifest that declares it: `go.mod` (not `// indirect`), `package.json` (all four dependency maps), `pyproject.toml` (`dependencies`, optional dependencies, `[dependency-groups]`, `[build-system].requires`), `requirements*.txt`, `requirements*.in`, `constraints*.txt`, `requirements/*.txt`, or an action in a workflow. Manifests in test paths and manifests that do not parse count nothing. |
| `duplicate_lines` | A line in a block of 6 or more lines that occurs in two files, or twice in one file without overlap. Tests, comments, imports and lone brackets do not count. |
| `orphan_definitions` | A function or class that only its own definition names, outside the tests and the documentation. A decorated definition counts as called, and so do the names that a runtime calls (`main`, `String`, `ServeHTTP`, ...). |

Test paths are `tests/`, `testdata/`, `testutil/`, `fixtures/`, `mocks/`, `__tests__/`, `test_*`, `*_test.*`, `*.spec.*`, `conftest.py` and `noxfile.py`.
A file with a control character in its name is not read.

## How the gate works

A pull request is compared with its base commit, so a repository stores no budget and no baseline file.
Each merge is the baseline of the next pull request.
A count goes down when a change removes slop, and it cannot go up again without a decision.

When a count goes up, the job fails and lists the new items.
To accept one, add a trailer with the metric and the reason to a commit of the pull request:

```text
Slopgate-Allow: dependencies cosign is needed to sign the release
```

The trailer names one or more metrics, separated by spaces or commas, in any case. The reason follows them.
Only commits of the pull request count, not the commits that the base branch gained meanwhile.

A Dependabot pull request cannot carry a trailer.
A bump that adds an item, for example a new transitive pin in a pip-compile file, fails and needs a person.

## Use it in a repository

```yaml
jobs:
  slopgate:
    runs-on: ubuntu-24.04
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@<commit> # fetch-depth: 0 is necessary; keep the default merge ref
        with:
          fetch-depth: 0
          persist-credentials: false
      - uses: omkhar/slopgate@<commit>
```

Run it on a checkout by hand:

```bash
python3 slopgate.py measure /path/to/checkout
```

## Evals

`python3 -m unittest` runs `test_slopgate.py`, which builds throwaway git repositories:

- Each class of slop (a suppression, a to-do marker, a new dependency, a copied block, a dead definition) must fail the gate and must be caught by exactly one metric.
- Ablation: with that one metric left out of `compare`, the same change passes. Each metric is needed by a case.
- Ordinary work (a used function, a version update, documentation, a repetitive test, a deletion) must pass.
- One test for each rule: which files are read, each manifest format, the window size, decorated and runtime-called names, trailers, the missing base, the stale base on a real merge commit, and a broken base manifest that must not block the pull request that fixes it.

`replay.py CLONE [COUNT]` replays the gate over the history of a real repository.
Run it before you change a metric or a threshold, and compare the result with the table below.

Replay of the last 40 merges of 11 repositories on 2026-12-20, 379 merges:

| Merges | Count | Would fail |
| --- | --- | --- |
| By a person | 298 | 52 (17 %) |
| By Dependabot | 81 | 0 |

The failures of a person: 32 for a new dependency (mostly a new action in a workflow), 19 for a suppression, 18 for a copied block and 2 for an orphan; some merges fail on more than one metric. An action counts one time for the repository, not one time for each workflow that uses it.
The replay does not read trailers, so it counts a merge that carried one as a failure.
The copied blocks in `fan-analysis` were real copies of regular expressions between two programs.
Tables of data with lone brackets were false alarms, and lone brackets no longer count.

## Known limitations

- The duplicate and orphan metrics read text. They do not parse the language.
- A name that a framework calls by reflection can count as an orphan. The comparison with the base hides the names that are there already.
- The gate does not see slop that adds no item, for example a needless abstraction that is called once.
- The gate compares counts. A swap that keeps the count passes: one new `TODO` for one removed `TODO`, or one new dependency for one removed. The trailer is written by the author of the pull request, so a reviewer must read the trailers.
- A name that a comment or a string mentions is not an orphan, so a comment can hide one.
- Code in `vendor/`, `dist/`, `node_modules/`, `third_party/`, a test path or a file type that slopgate does not read (for example `.rs`) is not measured.
- A manifest key that is not listed above (for example Poetry's `[tool.poetry.dependencies]`) is not read.
- The base is the first parent of the merge commit that `actions/checkout` makes for a pull request. A checkout of the head commit with a merge of the base branch in it compares with the wrong parent. Keep the default merge ref.
- A workflow file that gains an action that another workflow file already uses counts as a new dependency.
