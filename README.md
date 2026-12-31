# slopgate

`slopgate` measures slop in a git checkout and refuses a pull request that adds more.
It is one Rust program with three dependencies: `regex`, `serde_json` and `toml`.

## What it measures

Each gated metric is a list of items. Fewer items is better.

| Metric | An item is |
| --- | --- |
| `security_suppressions` | A line that turns off a security scanner: `# nosec`, `nosemgrep`, `zizmor: ignore`, `NOSONAR`, `nolint:gosec`, `gitleaks:allow`, `trivy:ignore`, `checkov:skip`, `tfsec:ignore`, `lgtm[...]`, `codeql[...]`, `pragma: allowlist secret`, the marks of other scanners, or `noqa` with a bandit rule (`S603`). |
| `suppressions` | A line that turns off another linter, for example `# noqa`, `//nolint`, `shellcheck disable=`, `@ts-ignore`, `#[allow(...)]`. `yamllint disable-line` does not count. |
| `lint_config` | A line that is not a comment in a linter's own file (`.shellcheckrc`, `.golangci.yml`, `ruff.toml`, `.eslintrc*`, `zizmor.yml`, `clippy.toml`, `osv-scanner.toml`, an ignore file, ...) or in a linter's section of `pyproject.toml`, `setup.cfg`, `tox.ini` or `Cargo.toml`. |
| `todo_markers` | A line outside the documentation with `TODO`, `FIXME`, `XXX` or `HACK`. |
| `dependencies` | A direct dependency, counted for each manifest that declares it: `go.mod` (not `// indirect`), `package.json` (all four dependency maps), `Cargo.toml`, `pyproject.toml` (`dependencies`, optional dependencies, `[dependency-groups]`, `[build-system].requires`), `requirements*.txt`, `requirements*.in`, `constraints*.txt`, `requirements/*.txt`. A line of such a requirements file that names a package by its address (`git+https://...`, `name @ https://...`) counts by the address without the revision. An `// indirect` module counts when a Go file of the module imports it. A package that does not come from the usual registry under its own name also counts by its source without the version, so a known one counts again when its source changes: `github:`, `git+`, `npm:`, a URL or a folder in `package.json` (also in `overrides` and `resolutions`), `git`, `path`, `registry` or `package` in `Cargo.toml` (also in `[patch]`), a `replace` in `go.mod`, `name @ url` or `[tool.uv.sources]` in `pyproject.toml`, and each option with an address (`--index-url`, `--extra-index-url`, ...) in a line of a requirements file, also in quotes, in two lines with a backslash between them, or as a variable (`${NAME}`). A variable that is only a version (`a==${V}`), an extra, a part of a marker, a hash, a package after `--no-binary` or `--only-binary`, a feature (`--use-feature`), an option of a build (`--global-option`), or the name of another list (`-r ${NAME}`) asks nothing. In a source, a number with a dot is a version, and a commit is none. A package of Poetry counts (`[tool.poetry.dependencies]`, its groups and `dev-dependencies`), and so do its source and each `[[tool.poetry.source]]`, but not PyPI. Another place for packages counts: a line with a registry or an address in `.npmrc`, `.yarnrc` or `.yarnrc.yml`, but not the usual registry and no list of allowed addresses (`approvedGitRepositories`) and no proxy (`https-proxy`); `[source]`, `[registries]`, `[registry]` and `[patch]` in `.cargo/config.toml`; and a `replace` in `go.work`. A list that a requirements file names with `-r` or `-c` is read like that file, whatever its name is, and an image in the Dockerfile that an action names (`FROM`, `COPY --from`) counts without its tag. An action or a container image that a step uses, counts one time for the repository, and so does the image of the `container` or of a service of a job, apart from the images of steps. An expression with images in it counts as a whole, without the tag and the digest of each image in quotes (the tag of an image before the last one with a `/` still counts). An image that is not in the line of its key, or whose key has a tag, an anchor or an alias before it, and a service that is only an image, count again with each edit of that job, and with an alias there with each edit of the workflow. An action at a full commit counts again when it goes to a tag or a branch, also when other uses of it without a commit are there. For an action that the base pins, a tag or a branch counts when its uses in a file become more, and either the file has fewer uses at a commit, or the repository has fewer and all uses without a commit in the file become more. A tag or a branch that is new for the action counts when all its uses without a commit in the file become more, or when its name is neither a plain version nor an old one of the action with other numbers: `v1` may become `v2`, and `v2-node20` may become `v3-node24`, but not `main`. A workflow that only gets another name has the same uses as before. The action also counts when it goes to another commit while its comment names only old versions or lost them; a comment with only a major version (`# v4`) may stay, because Dependabot leaves it so. A commit without a comment may move, because Dependabot moves it so. The action of slopgate itself counts also when the version in its comment goes down or is lost in a file, or when it is the version that runs and its comment names another one. The image of an action (`image: docker://...` in `action.yml`) counts too, and when nobody can read it in the line of its key, each edit of that file does, also when the line has a line end that only YAML knows. A `uses` key that does not name its action in the same line counts by its text, and so does a key that is not written out (`? key`, `*alias:`, or a quoted key with an escape). A key that is an expression with a text in it (`${{ 'uses' }}`) counts again with each edit of that file. Manifests in test paths and manifests that do not parse count nothing. Such a `package.json` counts as an unmeasured file. |
| `unpinned_packages` | A package that a script or a workflow fetches without a fixed version: `pip install x`, `npx --yes x`, `npm install -g x`, `go install x@latest`, `cargo install x`, `uses: x@main`, or a download that a shell or an interpreter runs (`curl ... \| sh`, `curl ... \| python3 -`, `bash <(curl ...)`, `eval "$(curl ...)"`), also with `2>&1`, with `&`, `;` or `\|` in a quoted address, behind `sudo -u x`, `timeout 9`, `time`, `nice`, `nohup`, `exec`, `command` or `X=1`, behind a filter (`tee`, `cat`, `sed`, `tr`, `base64`, `gunzip`, `gzip`, `zcat`, `unxz`, `xz`, `bunzip2`, `bzip2` or `zstd`; behind another one it does not count), in brackets (`\| (bash)`), or as the script of an interpreter (`python3 <(curl ...)`, `python3 -c "$(curl ...)"`). A script in quotes (`python3 "$DIR/a.py"`) counts too, because the quotes can hide what runs. So does a download to a file (`curl -o f`, `wget`, `curl ... > f`, `curl ... \| tee f`) that a command in the next 10 lines runs (`sh f`, `./f`) or makes a program (`chmod +x f`), when its address has no version (`1.2`, or `v1` in the address of a GitHub release), no date and no commit, and either no variable or also `latest`, `main`, `master`, `HEAD` or `stable`, and no command between them checks it (`sha256sum`, `hash_file`, `cosign verify`, `gpg --verify` or another name with `verify` or `checksum`, but not in a quoted text of `echo`, the name of a step, a comment or `--no-verify`); in the plain `body: |` below the `with:` of a step, which is the text of a release, such a download does not count, and neither does a file that is only a value of a function or of a list in one line, or one that ends as data does (`.json`, `.zip`), unless an interpreter gets it or a `chmod` or `install` before it can make a file a program. PowerShell counts in the form `irm ... \| iex` or `iex (irm ...)`, in a `.sh` file only behind `powershell` or `pwsh`, and `pip install` with `git+https://...` or an archive by its address when that has no version and no commit. A digit is taken for one: after the `@` of a `git+` address, and anywhere in the address of an archive. Behind a filter or a quoted address, a shell with a script of its own in quotes (`sh -c 'cat > a.list'`) counts only when the line can run the download again, for example with `sh`, `eval`, `python3`, `./a`, `$(...)` or `tar --to-command`. `npx x` without `--yes` does not count, and neither does a local `.whl` or `.tar.gz` file. YAML counts only in `.github/`. There a command also counts in the text that YAML and GitHub make of its line: with an escape in double quotes, in brackets, or in an expression that is only a text. In a shell script, a text that a variable gets and a here-document that `cat` or `tee` only writes are no commands (with `>&2`, only a download to a file is none), and neither is a comment or a quoted text of `echo` at the end of a line. |
| `duplicate_lines` | A line of a block of six lines in a row that stands in two places, in two files or twice in one file, outside the tests. The six lines are equal word for word, or they have other names and literals and at least 5 forms and 24 words and signs. In tests a block needs 6 lines, 5 different forms and 25 words; there up to two other lines may stand between two of its lines, and names and literals may differ. Comments, imports, lone brackets, `testdata/` and `fixtures/` do not count. |
| `orphan_definitions` | A function or class that nothing outside the tests uses. For Go, `deadcode` finds them; for Python, `vulture` does. For other languages, and when an analyser cannot run, an orphan is a definition that only its own line names; a decorated definition counts as called, and so do the names that a runtime calls (`main`, `String`, `ServeHTTP`, `fmt`, ...). |
| `hollow_tests` | A Python, Go, JavaScript, TypeScript or Rust test that proves nothing: it is switched off without a condition and without a reason, does nothing (no call and no check), cannot fail (`assert True`, `assertEqual(x, x)`), has the same body as another test, or only looks for words in the text of a source file or a document. |
| `idle_code` | A line of Python, Go, JavaScript, TypeScript or Rust that does nothing: a branch with the same single line as the code without it, or an error that is dropped without a comment (an `except Exception:` with only `pass` in the next line, `catch {}`). |
| `unmeasured_files` | A file that slopgate should read and cannot: for example, it is larger than 1 MiB, has a control character in its name, is a `package.json` that does not parse, is a submodule, is a test file with many tests or helpers that have no end, or is a link. A code file that the checkout holds in another encoding (`working-tree-encoding`) counts when its bytes differ from the committed ones, unless those have no letter. A manifest, a shell script or a file in `.github/` that slopgate reads and that git rewrites in an archive (`export-subst` with a `$Format:...$` in it) counts too, but not a shell script outside `.github/` where it gives only hashes and dates (`%H`, `%ci`). So does a pointer of Git LFS in place of a code file, of a workflow or an action, or of a `go.mod`, `go.work`, `package.json`, `pyproject.toml`, `Cargo.toml` or list of requirements, and each edit of it. Such a file could hide anything. An edit of a code file or of a `package.json` that could not be read before, and still cannot, counts as one more, and so does another target of a link, any edit of `.gitmodules`, and another commit of a submodule in `.github/`. A line of 4 KiB or more counts, and so does a command or a job name that is as long with the lines that it goes on in; an edit of it counts again. When the whole checkout is too much to read, one item says so. |
| `gate_workflow` | A workflow that names slopgate, or an action in `.github/actions/` that does. A name with an escape counts, and so does a job that is called `Slopgate` in any case, or whose name is an expression that could become `slopgate`; `${{ matrix.x }}` with plain values cannot. For such a job only the name, its matrix and the jobs that these need are compared. The whole file is compared when `jobs` is no plain key at the left edge, or a job has two names. When a text in quotes or in brackets goes on at the column of the keys of a job or before it, or a job stands in brackets of several lines or is an alias, nobody can say which lines are keys: that counts, and so does each later edit of that workflow. This metric is frozen: the pull request fails when the file changes, apart from line ends (CRLF or LF, and a missing last one), the version of an action and the runner. The executable bit and a byte order mark count as a change. A file of the gate that is no workflow and no `action.yml` is compared byte by byte. |

`logic_lines`, the lines of logic outside the tests, is in the report and is never gated.

Test paths are `tests/`, `testdata/`, `testutil/`, `fixtures/`, `mocks/`, `__tests__/`, `test_*`, `*_test.*`, `*.spec.*`, `conftest.py` and `noxfile.py`. In `.github/`, only a file of a type that slopgate does not read elsewhere is a test.
The patterns for suppressions ignore case, so `# NOQA` counts.
Text that is not UTF-8 is still read.

## How the gate works

A pull request is compared with its base commit, so a repository stores no budget and no baseline file.
Each merge is the baseline of the next pull request.
A count goes down when a change removes slop, and it cannot go up again without a decision.

The items are in two lists, and neither pays for the other:

- The floor: what version 2.1.0 counts. Its code finds these items, and its rule compares them: the count of a metric may not go up. So what version 2.1.0 refuses, this version refuses.
- The rest: `unpinned_packages`, `hollow_tests`, `idle_code`, the copies in tests, and what version 2.1.0 does not read, for example the marks of more linters, links and submodules. Here each new item fails, whatever else goes. An item is new when the base does not have it in the same file, or in the file that the change renamed to it (at least 90 % equal). For the mark of a linter, only the text from the mark on counts, so an edit of the code before it asks nothing. A mark, a hollow test, idle code or an unpinned package that leaves one file pays once for the same text in another. A copy in tests is new only when its new lines alone are enough for a copy: tests may repeat what they repeated before.

The report has one row and one trailer for both lists, and shows an item of both once. It names at most 1,000 items of each metric and stays under 1 MB; the verdict uses all.

When a list gets worse, the job fails, lists the new items and marks each one on its line in the pull request.
To accept one, add a trailer with the metric and the reason to a commit of the pull request:

```text
Slopgate-Allow: dependencies cosign is needed to sign the release
```

The trailer names one metric, or more with a comma after each but the last, in any case. The reason follows them.
A trailer without a reason is ignored, also when the reason has only characters that nobody sees.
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
It deletes the merged branch, because GitHub does not do that for this token.

## Use it in a repository

Copy [`consumer/slopgate.yml`](consumer/slopgate.yml) to `.github/workflows/slopgate.yml` and [`consumer/action.yml`](consumer/action.yml) to `.github/actions/slopgate/action.yml`.
Keep no other file in that folder. Add `/.github/actions/*` to the `directories` of the `github-actions` entry in `dependabot.yml`.
The `fetch-depth: 0` in the action is necessary. Keep the default merge ref.
The pull request that adds them needs the trailer `Slopgate-Allow: dependencies, gate_workflow <reason>`.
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
- The [audit workflow](.github/workflows/audit.yml) of this repository compares the gate workflow and the action of each public gated repository with `consumer/` every day. It expects the same action in git and in the archive that GitHub serves to a runner. It expects a supported version of slopgate and a release of `actions/checkout`. Two weeks after a release, no older version is supported. No pull request in a gated repository can change this job. It fails when it cannot read a repository. It has no stored key, so it does not audit a private repository yet.

## Evals

`cargo test` runs `tests/suite`, which builds throwaway git repositories:

- Each class of slop must fail the gate and must be caught by exactly one metric. The classes are in `gate.rs`: a suppression of each kind, a linter switched off in its config, a to-do marker, a new dependency, a package without a version, a copied block, a copy with other names, a dead definition, a test that proves nothing, a branch that changes nothing, a gate switched off and a gate removed.
- Ablation: with that one metric left out of `compare`, the same change passes. Each metric is needed by a case.
- Ordinary work must pass: a used function, a version update, documentation, a short block that tests repeat, a deletion, a bump of the gate and a row of plain calls.
- One test for each rule: which files are read, each manifest format, the window size, decorated and runtime-called names, trailers, the missing base, the stale base on a real merge commit, an analyser that fails, and a broken base manifest that must not block the pull request that fixes it.
- CI also runs the real `deadcode` and `vulture` on a small Go and Python checkout.

CI breaks each changed line of Rust with `cargo mutants --in-diff` and fails when no test notices.

`slopgate replay CLONE [COUNT]` replays the gate over the history of a real repository.
Run it before you change a metric or a threshold, and compare the result with the table below.

Replay of the last 40 merges of 12 repositories with version 2.6.0, 401 merges, without the analysers:

| Merges | Count | Would fail |
| --- | --- | --- |
| By a person | 299 | 105 (35 %) |
| By Dependabot | 102 | 0 |

The failures of a person: 49 for a new dependency (mostly a new action in a workflow), 29 for a copied block, 25 for a change of the gate, 19 for a hollow test, 15 for linter configuration, 13 for a security suppression, 5 for another suppression, 5 for an orphan and 1 for an unpinned package; some merges fail on more than one metric.
The replay does not read trailers, so it counts a merge that carried one as a failure.
The number is how often the gate asks for a decision, not how often it is right.

For that, two AI judges that did not see each other's answer labelled the stops in 666 past merges.
Version 2.6.0 stops 169 of them, the same as versions 2.2.0 to 2.5.0: 129 with slop and 28 without, as both judges say; about the others they differ, or nobody judged them.
What versions 2.3.0 to 2.6.0 count beyond version 2.2.0 is not in these merges, so only its tests show what it stops.
Version 2.1.0 stops 145: 112 with slop and 23 without.

## Known limitations

- The duplicate metric reads text. It does not parse the language. It does not see a copy in the code with other lines between its lines. In tests it compares a line with the next 4 places that are alike, so it can miss a copy there in a very large repository.
- The search for the second list has a budget of work and of memory for the whole checkout. 200 MB of ordinary source fit. Data in lines of nearly 4 KiB cost much more: 40 MB of such JSON end it. When the budget ends, the search stops, and `unmeasured_files` gets the item `the whole checkout: too much to read`. The first list is always complete. Until such a repository is smaller, each change to any tracked file needs a decision, also for `gate_workflow`, because nobody can say what went. A decision that allows `unmeasured_files` for it also allows everything that the search did not reach.
- When more than 500 files of a change are renamed and edited, only the renames without an edit are found.
- A copy in the tests that grows by a few lines in each of several pull requests passes.
- A table with equal rows, and code that only looks alike, count as copies, as in version 2.1.0. An edit that brings old copied lines together does too.
- Without an analyser, a name that a framework calls by reflection can count as an orphan, and a name in a string hides one. The comparison with the base hides the names that are there already.
- The gate does not see slop that adds no item, for example a needless class. `logic_lines` shows the size of a change and decides nothing.
- `unpinned_packages` does not see a download whose address is only a variable (`curl -o f "$URL"; sh f`), because the variable can hold a version, and it believes each check of a download without a look at what it checks. It does not read `.ps1` files. It does not read `docker run`: most images there are built in the same script.
- `idle_code` reads text and knows only the exact forms in the table. An error that is dropped in another way, for example `.catch(() => {})` or `rm x || true`, does not count: in the replayed repositories that was nearly always cleanup.
- `hollow_tests` reads text too. It does not see a check that is weak but can fail, or a test that calls the program and checks nothing: such a test still shows that nothing is raised, and the check can be in a place that is not in the text.
- The gate reads lines, not full YAML or TOML.
- Make the check required, and restrict who can edit `.github/` and `.gitattributes`. A reviewer must read each change to them.
- The gate compares the counts of the floor. A swap that keeps the count passes: one new `TODO` for one removed `TODO`, or one new dependency for one removed. The trailer is written by the author of the pull request, so a reviewer must read the trailers.
- The gate counts actions and does not judge their pins: a comment can name a version that the commit is not. Run `zizmor` with its online audits beside it, and review each pin that moves. For an action that the base uses both at a commit and at a tag, a change that takes the commit from one file, and gives the tag to a second and the commit to a third, asks nothing. A branch can also have the name of a version.
- A stricter linter configuration also adds lines to `lint_config`, and needs a trailer.
- `gate_workflow` works only while the gate runs. The audit checks the rest every day.
- The version in `Cargo.toml` must be that of the release, or no repository can take the release without a trailer.
- Give no job of a pull request the permission to write checks.
- An analyser that ran on the base and fails on the pull request fails the gate, so a file that it cannot read does not bring back the matching by name.
- An analyser loads the code of the pull request. `deadcode` runs with cgo off and `vulture` only parses, so neither runs that code, and the build keeps the checkout off Python's module path. Give the job no secret and a read-only token all the same.
- Outside `.github/`, code in `vendor/`, `dist/`, `node_modules/`, `third_party/` or `target/`, a `.min.js` or `.min.css` file, a test path or a file type that slopgate does not read is not measured.
- A manifest key that is not listed above (for example `[[tool.uv.index]]`) is not read, and neither is a `use` in `go.work`, which names a folder and no other source. A list that a requirements file names counts only when slopgate reads files of its type. A Dockerfile that a workflow builds is not read, and in the one of an action an image that an `ARG` names counts only as the variable. A package that goes back to the usual registry asks nothing, and an image that a matrix names counts only as the expression.
- The base is the first parent of the merge commit that `actions/checkout` makes for a pull request. A checkout of the head commit with a merge of the base branch in it compares with the wrong parent. Keep the default merge ref.
