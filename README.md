# slopgate

`slopgate` measures slop in a git checkout and refuses a pull request that adds more.
It is one Rust program with three dependencies: `regex`, `serde_json` and `toml`.

## What it measures

Each gated metric is a list of items. Fewer items is better.

| Metric | An item is |
| --- | --- |
| `security_suppressions` | A line that turns off a security scanner: `# nosec`, `nosemgrep`, `zizmor: ignore`, `NOSONAR`, `nolint:gosec`, `gitleaks:allow`, `trivy:ignore`, `checkov:skip`, `tfsec:ignore`, or `noqa` with a bandit rule (`S603`). |
| `suppressions` | A line that turns off another linter, for example `# noqa`, `//nolint`, `shellcheck disable=`, `@ts-ignore`, `#[allow(...)]`. |
| `lint_config` | A line that is not a comment in a linter's own file (`.shellcheckrc`, `.golangci.yml`, `ruff.toml`, `.eslintrc*`, `zizmor.yml`, `clippy.toml`, `osv-scanner.toml`, an ignore file, ...) or in a linter's section of `pyproject.toml`, `setup.cfg`, `tox.ini` or `Cargo.toml`. |
| `todo_markers` | A line outside the documentation with `TODO`, `FIXME`, `XXX` or `HACK`. |
| `dependencies` | A direct dependency, counted for each manifest that declares it: `go.mod` (not `// indirect`), `package.json` (all four dependency maps), `Cargo.toml`, `pyproject.toml` (`dependencies`, optional dependencies, `[dependency-groups]`, `[build-system].requires`), `requirements*.txt`, `requirements*.in`, `constraints*.txt`, `requirements/*.txt`. An action or a container image that a step uses counts one time for the repository. Manifests in test paths and manifests that do not parse count nothing. |
| `duplicate_lines` | A line in a block of 6 or more lines that occurs in two files, or twice in one file without overlap. A copy with other names and other literals also counts when the block has structure: at least 5 different line shapes and 24 tokens. Tests, comments, imports and lone brackets do not count. |
| `orphan_definitions` | A function or class that nothing outside the tests uses. For Go, `deadcode` finds them; for Python, `vulture` does. For other languages, and when an analyser cannot run, an orphan is a definition that only its own line names; a decorated definition counts as called, and so do the names that a runtime calls (`main`, `String`, `ServeHTTP`, `fmt`, ...). |
| `unmeasured_files` | A file that slopgate should read and cannot: for example, it is larger than 1 MiB or has a control character in its name. Such a file could hide anything. |
| `gate_workflow` | A workflow that names slopgate, or an action in `.github/actions/` that does. This metric is frozen: the pull request fails when the file changes, apart from line ends, the version of an action and the runner. |

`logic_lines`, the lines of logic outside the tests, is in the report and is never gated.

Test paths are `tests/`, `testdata/`, `testutil/`, `fixtures/`, `mocks/`, `__tests__/`, `test_*`, `*_test.*`, `*.spec.*`, `conftest.py` and `noxfile.py`. Nothing in `.github/` is a test path.
The patterns for suppressions ignore case, so `# NOQA` counts.
Text that is not UTF-8 is still read.

## How the gate works

A pull request is compared with its base commit, so a repository stores no budget and no baseline file.
Each merge is the baseline of the next pull request.
A count goes down when a change removes slop, and it cannot go up again without a decision.

When a count goes up, the job fails, lists the new items and marks each one on its line in the pull request.
To accept one, add a trailer with the metric and the reason to a commit of the pull request:

```text
Slopgate-Allow: dependencies cosign is needed to sign the release
```

The trailer names one metric, or more with a comma after each but the last, in any case. The reason follows them.
A trailer without a reason is ignored.
Only commits of the pull request count, not the commits that the base branch gained meanwhile.
`git log --grep=Slopgate-Allow` lists every exception that a repository made.

A Dependabot pull request cannot carry a trailer.
A bump that only changes a version passes without a person, also a bump of slopgate itself.
A bump that adds an item, for example a new transitive pin in a pip-compile file, fails and needs a person.

## Dependabot updates of this repository

Each external action is pinned in `.github/actions/`, not in a workflow file.
The [auto-merge workflow](.github/workflows/dependabot-auto-merge.yml) can then merge a passing update with the token of the job, and no stored key.
It merges only a pull request that has nothing but signed Dependabot commits, and it starts `CI` and `zizmor` on `main` afterwards.
It waits 20 minutes for the required check. If the check passes later, run the job again.

## Use it in a repository

Copy [`consumer/slopgate.yml`](consumer/slopgate.yml) to `.github/workflows/slopgate.yml` and [`consumer/action.yml`](consumer/action.yml) to `.github/actions/slopgate/action.yml`.
Keep no other file in that folder. Add `/.github/actions/*` to the `directories` of the `github-actions` entry in `dependabot.yml`.
The `fetch-depth: 0` in the action is necessary. Keep the default merge ref.
Then make `slopgate` a required status check.

The action builds slopgate from source at the pinned commit with the toolchain in `rust-toolchain.toml`.
It builds `deadcode` when the repository has Go and installs `vulture` when it has Python, at the versions in [`tools/`](tools).

Run it on a checkout by hand:

```bash
cargo run --release -- measure /path/to/checkout
```

## Who guards the gate

A pull request can edit the workflow that gates it. There are two defences:

- `gate_workflow` fails a pull request that changes the workflow and still runs the gate. It also reads each action in `.github/actions/` that names slopgate, and each file in `.github/actions/slopgate/`. It ignores a new version only when it is a full commit with a plain version comment, and a new runner only when it is a known Ubuntu label.
- The [audit workflow](.github/workflows/audit.yml) of this repository compares the gate workflow and the action of each public gated repository with `consumer/` every day. It expects the same action in git and in the archive that GitHub serves to a runner. It expects a supported version of slopgate and a release of `actions/checkout`. No pull request in a gated repository can change this job. It fails when it cannot read a repository. It has no stored key, so it does not audit a private repository yet.

## Evals

`cargo test` runs `tests/suite`, which builds throwaway git repositories:

- Each class of slop must fail the gate and must be caught by exactly one metric. The classes are in `gate.rs`: a suppression of each kind, a linter switched off in its config, a to-do marker, a new dependency, a copied block, a copy with other names, a dead definition, a gate switched off and a gate removed.
- Ablation: with that one metric left out of `compare`, the same change passes. Each metric is needed by a case.
- Ordinary work must pass: a used function, a version update, documentation, a repetitive test, a deletion, a bump of the gate and a row of plain calls.
- One test for each rule: which files are read, each manifest format, the window size, decorated and runtime-called names, trailers, the missing base, the stale base on a real merge commit, an analyser that fails, and a broken base manifest that must not block the pull request that fixes it.
- CI also runs the real `deadcode` and `vulture` on a small Go and Python checkout.

CI breaks each changed line of Rust with `cargo mutants --in-diff` and fails when no test notices.

`slopgate replay CLONE [COUNT]` replays the gate over the history of a real repository.
Run it before you change a metric or a threshold, and compare the result with the table below.

Replay of the last 40 merges of 11 repositories, 379 merges, without the analysers:

| Merges | Count | Would fail |
| --- | --- | --- |
| By a person | 298 | 61 (20 %) |
| By Dependabot | 81 | 0 |

The failures of a person: 32 for a new dependency (mostly a new action in a workflow), 26 for a copied block, 13 for a security suppression, 6 for another suppression, 4 for an orphan and 3 for linter configuration; some merges fail on more than one metric.
The replay does not read trailers, so it counts a merge that carried one as a failure.
The number is how often the gate asks for a decision. It is not how often the gate is right: nobody has labelled these merges yet.
Of the 9 merges that only the copies with other names caught, most were twin functions for two variants (two address families, two protocols, two limits); one was ordinary Go error handling.

## Known limitations

- The duplicate metric reads text. It does not parse the language.
- Without an analyser, a name that a framework calls by reflection can count as an orphan, and a name in a string hides one. The comparison with the base hides the names that are there already.
- The gate does not see slop that adds no item, for example a needless abstraction that is called once. `logic_lines` shows the size of a change and decides nothing.
- The gate reads lines, not full YAML or TOML.
- Make the check required, and restrict who can edit `.github/` and `.gitattributes`. A reviewer must read each change to them.
- The gate compares counts. A swap that keeps the count passes: one new `TODO` for one removed `TODO`, or one new dependency for one removed. The trailer is written by the author of the pull request, so a reviewer must read the trailers.
- A stricter linter configuration also adds lines to `lint_config`, and needs a trailer.
- `gate_workflow` works only while the gate runs. The audit checks the rest every day.
- An analyser that ran on the base and fails on the pull request fails the gate, so a file that it cannot read does not bring back the matching by name.
- An analyser loads the code of the pull request. `deadcode` runs with cgo off and `vulture` only parses, so neither runs that code, and the build keeps the checkout off Python's module path. Give the job no secret and a read-only token all the same.
- Outside `.github/`, code in `vendor/`, `dist/`, `node_modules/`, `third_party/` or `target/`, a `.min.js` or `.min.css` file, a test path or a file type that slopgate does not read is not measured.
- A manifest key that is not listed above (for example Poetry's `[tool.poetry.dependencies]`) is not read.
- The base is the first parent of the merge commit that `actions/checkout` makes for a pull request. A checkout of the head commit with a merge of the base branch in it compares with the wrong parent. Keep the default merge ref.
