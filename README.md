# slopgate

`slopgate` measures slop in a git checkout and refuses a pull request that adds more.
It is one Python file with no dependency outside the standard library.

## What it measures

Each metric is a list of items. Fewer items is better.

| Metric | An item is |
| --- | --- |
| `suppressions` | A line that turns off a linter or a scanner, for example `# noqa`, `//nolint`, `shellcheck disable=`, `zizmor: ignore`. |
| `todo_markers` | A line outside the documentation with `TODO`, `FIXME`, `XXX` or `HACK`. |
| `dependencies` | A direct dependency in `go.mod`, `package.json`, `pyproject.toml`, a `requirements*.txt` file, or an action in a workflow. |
| `duplicate_lines` | A line in a block of 6 or more lines that occurs in two places. Tests, comments, imports and lone brackets do not count. |
| `orphan_definitions` | A function or class that only its own definition names, outside the tests and the documentation. |

The report also shows the line counts of code, tests, configuration and documentation. These counts do not fail a build.

## How the gate works

A pull request is compared with its base commit, so a repository stores no budget and no baseline file.
Each merge is the baseline of the next pull request.
A count goes down when a change removes slop, and it cannot go up again without a decision.

When a count goes up, the job fails and lists the new items.
To accept one, add a trailer with the metric and the reason to a commit of the pull request:

```text
Slopgate-Allow: dependencies cosign is needed to sign the release
```

A Dependabot pull request cannot add a trailer. Thus a dependency update cannot add slop.

## Use it in a repository

```yaml
jobs:
  slopgate:
    runs-on: ubuntu-24.04
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@<commit> # fetch-depth: 0 is necessary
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

`python3 -m unittest` runs the evals in `test_slopgate.py`:

- Each class of slop (a suppression, a to-do marker, a new dependency, a copied block, a dead definition) must fail the gate.
- Each class must be caught by exactly one metric. This is the ablation: without that metric the case passes. A metric that no case needs must be deleted.
- Ordinary work (a used function, a version update, documentation, a repetitive test, a deletion) must pass.

`evals/replay.py CLONE [COUNT]` replays the gate over the history of a real repository.
Run it before you change a metric or a threshold, and compare the result with the table below.

Replay of the last 40 merges of 11 repositories on 2026-12-20, 379 merges:

| Merges | Count | Would fail |
| --- | --- | --- |
| By a person | 298 | 51 (17 %) |
| By Dependabot | 81 | 0 |

The failures were new actions in workflows, new suppressions, and copied blocks.
A sample of the copied blocks was read by hand: the blocks in `fan-analysis` were real copies of regular expressions between two programs.
Tables of data with lone brackets were false alarms, and lone brackets no longer count.

## Known limitations

- The duplicate and orphan metrics read text. They do not parse the language.
- A name that a framework calls by reflection can count as an orphan. The comparison with the base hides the names that are there already.
- The gate does not see slop that adds no item, for example a needless abstraction that is called once.
