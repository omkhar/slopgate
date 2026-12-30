//! What is asked about each time it is new, and what a kind of item pays for.

use crate::common::{Files, GATE_ACTION, GATE_WORKFLOW, Repo, failing, keys, measured};

const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CI: &str = ".github/workflows/ci.yml";
const NONE: [&str; 0] = [];

/// The metrics that stop a change.
fn stops(base: Files, change: Files) -> Vec<&'static str> {
    let repo = Repo::new(base);
    let before = repo.measure();
    repo.commit(change, "change");
    failing(&before, &repo.measure())
}

fn workflow(steps: &str) -> String {
    format!("on:\n  push:\njobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: make\n{steps}")
}

fn added_step(step: &str) -> Vec<&'static str> {
    stops(&[(CI, &workflow(""))], &[(CI, &workflow(&step.replace("SHA", SHA)))])
}

#[test]
fn a_new_action_is_asked_about_whoever_makes_it() {
    for step in [
        "      - uses: actions/checkout@SHA # v7\n",
        "      - uses: actions/setup-python@SHA # v6\n        with:\n          pip-install: evil\n",
        "      - uses: actions-hub/checkout@SHA # v7\n",
        "      - uses: acme/tools@SHA # v1\n",
        "      - uses: acme/../evil/x@SHA # v1\n",
        "  b:\n    uses: acme/tools/.github/workflows/x.yml@SHA\n    secrets: inherit\n",
        "  b:\n    steps: &s\n    - uses: acme/tools@SHA # v1\n  c:\n    steps: *s\n",
        "  b:\n    permissions: write-all\n    environment: production\n    steps:\n      - uses: actions/checkout@SHA\n",
    ] {
        assert_eq!(added_step(step), ["dependencies"], "{step}");
    }
    let action = format!("runs:\n  using: composite\n  steps:\n    - uses: actions/setup-node@{SHA} # v6\n");
    assert_eq!(stops(&[(CI, &workflow(""))], &[(".github/actions/x/action.yml", &action)]), ["dependencies"]);
    // Another use, or another version, of an action that the base has is no new dependency.
    let node = |more: &str| workflow(&format!("      - uses: actions/setup-node@{SHA} # v6\n{more}"));
    let more = "        with:\n          node-version: ${{ matrix.node }}\n";
    assert_eq!(stops(&[(CI, &node(""))], &[(CI, &node("")), (".github/workflows/z.yml", &node(more))]), NONE);
    assert_eq!(stops(&[(CI, &node(""))], &[(CI, &node("").replace("aaa", "bbb").replace("v6", "v7"))]), NONE);
}

#[test]
fn a_use_that_does_not_name_its_action_in_its_line_is_asked_about() {
    for step in [
        "      - uses:\n\n          evil/x@SHA\n",
        "      - uses: &a evil/x@SHA\n",
        "      - uses: !!str evil/x@SHA\n",
        "      - &a uses: >-\n          evil/x@v1\n",
        "      - \"\\x75ses\": evil/x@v1\n",
        "      - ? uses\n        : evil/x@v1\n",
        "      - {name: a, uses:\n          evil/x@v1}\n",
        "      - {uses: ./a, name: x}\n",
        "      - *k : evil/x@v1\n",
        "      - {name: x, *k : evil/x@v1}\n",
        "      - ? \"us\\\n          es\"\n        : evil/x@v1\n",
        "      - {name: x, \"us\\\n          es\": evil/x@v1}\n",
        "      - {\"\\x75ses\":evil/x@v1}\n",
        "      - {!!str uses: x}\n",
        "      - {!<tag:yaml.org,2002:str> uses: x}\n",
        "      - &a !!str uses: x\n",
        "    steps: [uses: x]\n",
        "      - {\"uses\":!!str evil/x@v1}\n",
        "      - {\"uses\":*V}\n",
        "      - {'uses':&a \"evil/x@v1\"}\n",
        "      - {\"uses\":\"\\x65vil/x\\x40v1\"}\n",
        "      - {uses: *V, name: \"{uses:known/x@v1\"}\n",
    ] {
        assert_eq!(added_step(step), ["dependencies"], "{step}");
    }
    // A use in a name does not stand for the one beside it.
    let two = |more: &str| workflow(&format!("      - uses: known/x@v1\n{more}"));
    let hidden = "      - {uses: *V, name: \"{uses:known/x@v1\"}\n";
    assert_eq!(stops(&[(CI, &two(""))], &[(CI, &two(hidden))]), ["dependencies"]);
    assert_eq!(added_step("      - {\"uses\":\"known/x@v1\"}\n"), ["dependencies"]);
    assert_eq!(
        keys(&measured(&[(CI, &two("      - {\"uses\":\"known/x@v1\"}\n"))]), "dependencies"),
        ["action:known/x"]
    );
    // Two uses in one line, each with its name.
    let both = workflow("    steps: [{uses: known/x@v1}, {uses: known/y@v1}]\n");
    assert_eq!(keys(&measured(&[(CI, &both)]), "dependencies"), ["action:known/x", "action:known/y"]);
    let of = |name: &str| workflow(&format!("      - uses:\n          {name}@v1\n"));
    assert_eq!(keys(&measured(&[(CI, &of("evil/x"))]), "dependencies"), ["action:- uses: evil/x@v1"]);
    let two = format!("jobs: {{a: {{steps: [{{uses: known/x@{SHA}}}, {{uses:\n  evil/x@v1}}]}}}}\n");
    assert_eq!(keys(&measured(&[(CI, &two)]), "dependencies").len(), 2);
    for step in
        ["      - uses: ../tools/x\n", "      - uses: $/tools/x\n", "      - run: echo uses: x\n", "        uses:x\n"]
    {
        assert_eq!(added_step(step), NONE, "{step}");
    }
    for text in ["**Note**: x", "*) : ;;", "\"a\" \\", "echo \"a: b\"", "[ -n \"$a\" ]", "{ a; }", "- a, \"b\""] {
        let step = format!("      - run: |\n          {text}\n          true\n");
        assert_eq!(added_step(&step), NONE, "{step}");
    }
}

#[test]
fn a_key_that_is_an_expression_is_asked_about() {
    for text in [
        "      - ${{ 'uses' }}: evil/x@v1\n",
        "      - '${{ ''uses'' }}': evil/x@v1\n",
        "      - {\"${{'uses'}}\":evil/x@v1}\n",
        "      - {name: x, &a \"${{ 'uses' }}\": evil/x@v1}\n",
        "      - {\"${{\n          'uses' }}\": evil/x@v1}\n",
        "      - {\"${{ 'uses'\n          }}\": evil/x@v1}\n",
        "    ${{ 'container' }}: evil\n",
        "    ${{ 'services' }}:\n      a:\n        image: evil\n",
        "  b:\n    ${{ 'uses' }}: evil/x/.github/workflows/y.yml@v1\n",
    ] {
        assert_eq!(added_step(text), ["dependencies"], "{text}");
        // What it means can stand anywhere in the file.
        let (base, head) = (workflow(text), workflow(text).replace("make", "test"));
        assert_eq!(stops(&[(CI, &base)], &[(CI, &head)]), ["dependencies"], "{text}");
    }
    let action = |step: &str| format!("runs:\n  using: composite\n  steps:\n    - {step}\n");
    let (name, plain) = (".github/actions/x/action.yml", action("run: make"));
    assert_eq!(stops(&[(name, &plain)], &[(name, &action("${{ 'uses' }}: evil/x@v1"))]), ["dependencies"]);
    for text in [
        "      - run: echo ${{ 'a' }}:b\n",
        "      - run: |\n          ${{ matrix.a }}: b\n          \"${{ matrix.a }}\": b\n",
        "      - if: ${{ a == 'b' }}\n        run: x\n",
        "      - run: x\n        env: {A: \"${{ 'b' }}\"}\n",
    ] {
        assert_eq!(added_step(text), NONE, "{text}");
    }
}

#[test]
fn a_new_kind_of_item_pays_only_for_its_own_kind() {
    let big = format!("x = 1\n{}", "#".repeat(1 << 20));
    let evil = ("big.py", big.as_str());
    let bad = ("package.json", "{\"a\":1,}");
    assert_eq!(stops(&[bad], &[("package.json", "{}"), evil]), ["unmeasured_files"]);
    // The same file, now unread for a reason that counted before.
    assert_eq!(stops(&[bad], &[("package.json", &big)]), ["unmeasured_files"]);
    let odd = workflow("      - uses:\n          evil/old@v1\n");
    assert_eq!(stops(&[(CI, &odd)], &[(CI, &workflow("      - uses: evil/new@v1\n"))]), ["dependencies"]);
    let swap = |remove: &str, more: Files, prepare: &dyn Fn(&Repo)| {
        let repo = Repo::new(&[("a.py", "x = 1\n"), ("old.py", &big)]);
        prepare(&repo);
        repo.commit(&[], "prepare");
        let before = repo.measure();
        repo.git(&["rm", "-q", "--cached", remove]);
        _ = std::fs::remove_file(repo.root.join(remove));
        repo.commit(more, "change");
        failing(&before, &repo.measure())
    };
    let link =
        |repo: &Repo| std::os::unix::fs::symlink("/etc/hosts", repo.root.join("l.py")).expect("the link is made");
    assert_eq!(swap("l.py", &[evil], &link), ["unmeasured_files"]);
    assert_eq!(swap("l.py", &[("l.py", &big)], &link), ["unmeasured_files"]);
    assert_eq!(swap("l.py", &[bad], &link), ["unmeasured_files"]);
    // GitHub runs what is in its folder, so a test of an unknown type counts there, and for nothing else.
    let hidden = ".github/tests/a.bin";
    assert_eq!(swap(hidden, &[evil], &|repo| _ = repo.write(hidden, &big)), ["unmeasured_files"]);
    let sample = "tests/a.bin";
    assert_eq!(swap(sample, &[evil], &|repo| _ = repo.write(sample, &big)), ["unmeasured_files"]);
    let more = format!("{big}#");
    assert_eq!(stops(&[(hidden, &big)], &[(hidden, &more)]), NONE, "an edit of a file without code");
    // A large file that gets another name is no new one.
    assert_eq!(swap("old.py", &[evil], &|_| ()), NONE);
    assert_eq!(
        stops(&[("a.py", "x\n"), bad], &[("package.json", "{}"), ("web/package.json", "{,}")]),
        ["unmeasured_files"]
    );
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{SHA},lib")]);
    let before = repo.measure();
    repo.git(&["rm", "-q", "--cached", "lib"]);
    repo.commit(&[evil], "change");
    assert_eq!(failing(&before, &repo.measure()), ["unmeasured_files"]);
}

#[test]
fn quoted_names_that_could_be_the_gate_are_one_item() {
    let name = "    name: 'slop${{ ''}}'' && ''gate'' }}'\n    steps:\n      - run: make\n";
    let text = format!("on: push\njobs:\n  a:\n{name}  b:\n{name}");
    let found = measured(&[(CI, &text)]);
    // The two readings of the lines see the same text here.
    assert_eq!(found.more["gate_workflow"].iter().map(|item| item.line).collect::<Vec<_>>(), [4]);
    assert_eq!(stops(&[(CI, &text)], &[(CI, &text.replacen("make", "test", 1))]), ["gate_workflow"]);
}

#[test]
fn a_job_that_could_have_the_name_of_the_gate_belongs_to_it() {
    let job =
        |name: &str| format!("on:\n  push:\njobs:\n  a:\n    runs-on: x\n{name}\n    steps:\n      - run: make\n");
    let matrix =
        |values: &str| format!("    name: ${{{{ matrix.os }}}}\n    strategy:\n      matrix:\n        os: {values}");
    let added = |text: &str| stops(&[("README.md", "x\n")], &[(CI, text)]);
    for name in [
        "    name: \"slop\\x67ate\"",
        "    name: \"slop\\\n      gate\"",
        "    name: slop${{ 'gate' }}",
        "    name: 'slop${{ ''gate'' }}' # x",
        "    name: s${{ 'lop' }}gate",
        "    name: ${{ '}}' && 'slopgat' }}e",
        "    name: ${{ 'slop' }}g${{ 'ate' }}",
        "    name: slop${{\n      'gate' }}",
        "    \"name\": ${{ inputs.name }}",
        "    name:\n      slop${{ 'gate' }}",
        "    name: >-\n      slop${{ 'gate' }}",
        "    name: *n",
        "    ? name\n    : slop${{ 'gate' }}",
        "  b: {name: \"${{ 'slopgate' }}\", steps: []}",
        &matrix("[\"${{ 'slopgate' }}\"]"),
        &matrix("[*n]"),
        "    env:\n      A: \"\\u000aon:\"\n    name: slop${{ 'gate' }}",
        "   # x\n    name: slop${{ 'gate' }}",
        "    steps:\n      - run: echo \\\n    name: slop${{ 'gate' }}",
        "    env: {A: \"a\nb\"}\n    name: slop${{ 'gate' }}",
        "    name: slop${{ 'gate' }}\t# x",
        "    name: Slopgate\t# x",
        "    name: \"Slopgate\"\t",
        "    name: \"\n      Slopgate\"",
        "    name: '\n      Slopgate'",
        "    name: 'slop${{ ''}}'' && ''gate'' }}'",
    ] {
        assert_eq!(added(&job(name)).last(), Some(&"gate_workflow"), "{name}");
    }
    assert_eq!(added("on: push\njobs: {a: {name: \"${{ 'x' }}\", steps: []}}\n"), ["gate_workflow"]);
    assert_eq!(added("{on: push, jobs: {a: {name: \"${{ 'x' }}\", steps: []}}}\n"), ["gate_workflow"]);
    for name in [
        "    name: Test (${{ matrix.os }})",
        "    name: ${{ matrix.os }} / ${{ matrix.version }}",
        "    name: ${{ matrix.os }} tests",
        "    name: gate",
        "    name: 'it''s ${{ matrix.os }}'",
        "    name: \"a \\u00e9\"",
        "    env:\n      name: ${{ github.ref }}",
        "    permissions: {}",
        "    name: slop${{ 'gate' }}#x",
        &matrix("[a, b]"),
    ] {
        assert_eq!(added(&job(name)), NONE, "{name}");
    }
    let step = "      - uses: ./a\n        with:\n          name: ${{ github.ref }}\n      - name: ${{ github.ref }}\n        run: x\n";
    assert_eq!(added(&format!("env: {{A: b}}\n{}name: ${{{{ x }}}}\n", workflow(step))), NONE);
}

#[test]
fn only_what_an_open_job_name_is_made_of_is_frozen() {
    let text = "on: push\njobs:\n  plan:\n    runs-on: x\n    steps:\n      - run: plan\n  other:\n    steps:\n      - run: other\n  test:\n    name: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: ${{ fromJSON(needs.plan.outputs.os) }}\n    needs: plan\n    steps:\n      - run: make\n";
    let edit = |old: &str, new: &str| {
        assert!(text.contains(old), "{old}");
        stops(&[(CI, text)], &[(CI, &text.replace(old, new))])
    };
    for (old, new) in [
        ("run: make", "run: make all"),
        ("run: other", "run: more"),
        ("  other:", "  # x\n  other:"),
        ("    name: ${{ matrix.os }}\n", ""),
    ] {
        assert_eq!(edit(old, new), NONE, "{new}");
    }
    for (old, new) in [
        ("name: ${{ matrix.os }}", "name: slop${{ matrix.os }}"),
        ("outputs.os)", "outputs.name)"),
        ("run: plan", "run: echo os=slopgate"),
        ("    steps:\n      - run: other", "    name: ${{ inputs.a }}\n    steps:\n      - run: other"),
        ("run: other", "run: slopgate"),
    ] {
        assert_eq!(edit(old, new), ["gate_workflow"], "{new}");
    }
    // An alias, and a name that goes on, can take their text from anywhere.
    for name in ["*n", "\"${{ inputs.a\n      }}\"", ">-\n      ${{ inputs.a }}"] {
        let text = text.replace("${{ matrix.os }}", name);
        assert_eq!(
            stops(&[(CI, &text)], &[(CI, &text.replace("run: other", "run: more"))]),
            ["gate_workflow"],
            "{name}"
        );
    }
}

#[test]
fn a_workflow_whose_jobs_are_not_at_the_left_edge_is_compared_as_a_whole() {
    let name = "name: ${{ format('slop{0}', 'gate') }}";
    let added = |text: &str| stops(&[("README.md", "x\n")], &[(CI, text)]);
    for text in [
        format!(" on: push\n jobs:\n   a:\n     {name}\n"),
        format!("--- {{on: push, jobs: {{a: {{{name}}}}}}}\n"),
        format!("---\n on: push\n jobs:\n   a:\n     {name}\n"),
        format!("on: push\nenv: {{A: \"\njobs:\n \"}}\njobs:\n  a:\n    {name}\n"),
        " on: push\n jobs:\n   a:\n     steps: []\n".to_owned(),
        "on: push\n".to_owned(),
        // GitHub refuses a second name, so nobody can say which one counts.
        "on: push\njobs:\n  a:\n    name: b\n    name: c\n".to_owned(),
    ] {
        assert_eq!(added(&text), ["gate_workflow"], "{text}");
    }
    for text in ["# x\n\n---\non: push\njobs:\n  a:\n    steps: []\n", "\"on\": push\n'jobs':\n  a:\n    name: b\n", ""]
    {
        assert_eq!(added(text), NONE, "{text}");
    }
    assert_eq!(
        stops(&[("README.md", "x\n")], &[(".github/actions/a/action.yml", "runs:\n  using: composite\n")]),
        NONE
    );
}

#[test]
fn a_name_of_the_gate_that_a_line_end_splits_counts() {
    for end in ["\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"] {
        let text = format!("on: push\njobs:\n  a:\n    name: \"slop\\{end}      gate\"\n    steps: []\n");
        assert_eq!(stops(&[("README.md", "x\n")], &[(CI, &text)]), ["gate_workflow"], "{end:?}");
        assert_eq!(stops(&[("README.md", "x\n")], &[(CI, &text.replace("slop", "slow"))]), NONE, "{end:?}");
    }
}

#[test]
fn what_is_familiar_is_so_at_each_line_end() {
    for end in ['\r', '\u{85}', '\u{2028}'] {
        assert_eq!(
            added_step(&format!("      # x{end}      - run: npx speed@latest\n")),
            ["unpinned_packages"],
            "{end:?}"
        );
        let linted = workflow(&format!("      # x{end}rules: {{}}\n"));
        assert_eq!(stops(&[("README.md", "x\n")], &[(LINT_WORKFLOW, &linted)]), ["lint_config"], "{end:?}");
    }
}

#[test]
fn a_package_that_a_script_installs_is_new_in_a_manifest() {
    let script = ("tools.sh", "#!/bin/sh\npip install ruff==0.9\nnpm install -g prettier@3.6.2\n");
    let package = r#"{"devDependencies": {"prettier": "3.6.2"}}"#;
    assert_eq!(stops(&[script], &[("requirements.txt", "ruff==0.9\n")]), ["dependencies"]);
    assert_eq!(stops(&[script], &[("package.json", package)]), ["dependencies"]);
    let newer = package.replace("3.6.2", "3.7.0");
    assert_eq!(stops(&[script, ("package.json", package)], &[("package.json", &newer)]), NONE);
}

const LINT_WORKFLOW: &str = ".github/workflows/zizmor.yml";

#[test]
fn a_new_workflow_with_the_name_of_a_linter_is_asked_about() {
    assert_eq!(stops(&[("README.md", "x\n")], &[(LINT_WORKFLOW, &workflow(""))]), ["lint_config"]);
}

#[test]
fn what_an_earlier_version_did_not_read_pays_for_nothing() {
    let go = |module: &str, blank: &str| format!("module a\nrequire{blank}(\n\t{module} v1.0.0\n)\n");
    assert_eq!(stops(&[("go.mod", &go("x.y/z", ""))], &[("go.mod", &go("q.r/s", " "))]), ["dependencies"]);
    assert_eq!(stops(&[("go.mod", &go("x.y/z", ""))], &[("go.mod", &go("q.r/s", ""))]), ["dependencies"]);
    assert_eq!(stops(&[("go.mod", &go("x.y/z", ""))], &[("go.mod", &format!("{}// x\n", go("x.y/z", "")))]), NONE);
    let lint = |section: &str, line: &str| format!("[{section}]\n{line}\n");
    let hidden = lint("\"to\\u006fl\".ruff", "line-length = 9");
    let plain = lint("tool.ruff", "ignore = ['E']");
    assert_eq!(stops(&[("pyproject.toml", &hidden)], &[("pyproject.toml", &plain)]), ["lint_config"]);
    // Beside the same line in a section that counted.
    let mypy = lint("tool.mypy", "line-length = 9");
    let (one, two) = (format!("{hidden}{mypy}"), format!("{mypy}ignore = ['E']\n"));
    assert_eq!(stops(&[("pyproject.toml", &one)], &[("pyproject.toml", &two)]), ["lint_config"]);
    assert_eq!(measured(&[("pyproject.toml", &one)]).of("lint_config").last().map(|item| item.line), Some(4));
    assert_eq!(
        stops(&[("pyproject.toml", &lint("tool.ruff", "line-length = 9"))], &[("pyproject.toml", &plain)]),
        NONE
    );
}

#[test]
fn the_first_install_of_the_gate_is_asked_about() {
    let gate = include_str!("../../consumer/slopgate.yml");
    let action = include_str!("../../consumer/action.yml");
    let whole = include_str!("../../consumer/workflow-only.yml");
    let both = ["dependencies", "gate_workflow"];
    assert_eq!(stops(&[("a.py", "x = 1\n")], &[(GATE_WORKFLOW, gate), (GATE_ACTION, action)]), both);
    assert_eq!(stops(&[("a.py", "x = 1\n")], &[(GATE_WORKFLOW, whole)]), both);
}

#[test]
fn an_open_job_name_holds_the_jobs_that_it_needs() {
    let name = ".github/workflows/a.yml";
    let of = |said: &str| {
        format!(
            "on: push\njobs:\n  plan:\n    steps:\n      - run: {said}\n  test:\n    needs: plan\n    \
             name: slop${{{{ needs.plan.outputs.x }}}}\n    steps:\n      - run: test\n"
        )
    };
    let repo = Repo::new(&[(name, &of("echo one"))]);
    let base = repo.measure();
    let shown: Vec<&str> = base.more["gate_workflow"].iter().map(slopgate::Item::text).collect();
    assert_eq!(shown, [".github/workflows/a.yml: a job can get the name of the gate: slop${{ needs.plan.outputs.x }}"]);
    repo.commit(&[(name, &of("echo two"))], "change");
    assert_eq!(failing(&base, &repo.measure()), ["gate_workflow"]);
}

#[test]
fn a_matrix_that_only_the_run_knows_opens_a_job_name() {
    let of = |values: &str| {
        let text = format!(
            "on: push\njobs:\n  test:\n    strategy:\n      matrix:\n        os: {values}\n      max-parallel: 2\n    \
             name: ${{{{ matrix.os }}}}\n    steps:\n      - run: test\n"
        );
        keys(&measured(&[(".github/workflows/a.yml", &text)]), "gate_workflow").len()
    };
    assert_eq!(of("[a, b]"), 0);
    assert_eq!(of("${{ fromJSON(vars.OS) }}"), 1);
}

#[test]
fn a_job_name_that_nobody_can_follow_holds_the_whole_workflow() {
    let workflow = ".github/workflows/a.yml";
    let of = |name: &str, key: &str, other: &str| {
        format!(
            "on: push\njobs:\n  test:\n    {key}\n    name: {name}\n    steps:\n      - run: test\n  \
             other:\n    steps:\n      - run: {other}\n"
        )
    };
    let stops = |name: &str, key: &str| {
        let repo = Repo::new(&[(workflow, &of(name, key, "one"))]);
        let base = repo.measure();
        let names = base.more["gate_workflow"].iter().filter(|item| item.text().contains("the name of the gate"));
        assert_eq!(names.map(|item| item.line).collect::<Vec<_>>(), [5], "{name}");
        repo.commit(&[(workflow, &of(name, key, "two"))], "an edit of another job");
        !failing(&base, &repo.measure()).is_empty()
    };
    assert!(!stops("slop${{ inputs.x }}", "needs: []"));
    assert!(!stops("\"slop${{ inputs.x }}\"", "needs: []"));
    assert!(!stops("'slop${{ inputs.x }}'", "needs: []"));
    assert!(stops("slop${{ inputs.x }}", "strategy: *list"), "an alias");
    assert!(stops("slop${{ inputs.x", "needs: []"), "an expression that goes on");
    assert!(stops("\"slop${{ inputs.x }}\n      \"", "needs: []"), "a quote that goes on");
    assert!(stops("'slop${{ inputs.x }}\n      '", "needs: []"), "another quote that goes on");
    assert!(stops("*name", "needs: []"));
}

#[test]
fn a_job_whose_keys_nobody_can_find_is_asked_about() {
    let of = |job: &str, run: &str| {
        let last = format!("  last:\n    runs-on: x\n    steps:\n      - run: {run}\n");
        format!("on: push\njobs:\n  a:\n    runs-on: x\n{job}\n{last}")
    };
    let name = "    name: slop${{ 'gate' }}";
    // A text goes on at the column of a key, or before it, and a key comes after it.
    for text in [
        "    env:\n      A: \"x\n   y\"\n    name: b",
        "    env:\n      A: 'it''s\n   y'\n    name: b",
        "    env:\n      A: \"x\\\"\n   y\"\n    name: b",
        "    env:\n      A: \"x\n  b\n   c\"\n    name: b",
        "    env:\n      A: \"x\n  b:\n   c: y\"\n    name: b",
        "    env:\n      A: &a !!str \"x\n   y\"\n    name: b",
        "    env:\n      \"A\": \"x\n        z\n   y\"\n    name: b",
        "    env: {A: b', B: \"x\n   }\"}\n    name: b",
        "    env: {\"A\":\"}\",'B':'}',C: x \"y, D: \"}\",\n   E: z}\n    name: b",
        "    env: {A: [b], B: b[,\n   E: z}\n    name: b",
        "    env: # \"\n      A: x\n        \"y\n      B: \"x\n   y\"\n    name: b",
        "    env:\n      A: |\n        \"y\n      B: \"x\n   y\"\n    name: b",
        "    env:\n      A: \"x\n       b\"\n      B: \"x\n   y\"\n    name: b",
        "    container:\n      env:\n        A: \"x\n    b\"\n      image: x",
        "    container:\n      env: {\n    }\n      image: x",
        "    container:\n      env:\n        A: \"x\n  b\"\n      image: x",
        "    env:\n      A: {B: ${{ c }},\n   E: z}\n    name: b",
        "    needs: [b, \"]\n   y\"]\n    name: b",
        "    steps:\n      - x\n      - \"x\n   y\"",
        "    strategy:\n      matrix: {\n    }\n      image: x",
        "    steps:\n      - \"x\n   y\"",
        "    steps:\n      - ? x\n        : \"x\n   y\"",
        "    env: [a\n          \"b, \"c]\n   x: y\n          \"]\n    name: Slopgate",
        "    env: [#, \"b\n          c, \"\n   x: y\"]\n    name: Slopgate",
        "    env: ['b'#, \"b\n          , \"\n   x: y\"]\n    name: Slopgate",
        "    env: {a: b\n          'c, d: 'e}\n   x: y\n          '}\n    name: Slopgate",
        "  b: {\n    name: Slopgate,\n    steps: []}",
        "  b:\n    {name: Slopgate, steps: []}",
        "  b: {\nname: Slopgate, steps: []}",
        "  b: &a !!map {\nname: Slopgate, steps: []}",
        "  b: *a",
        "  \"b\" : *a # x",
    ] {
        let (base, head) = (of("    name: b", "make"), of(text, "make"));
        assert_eq!(stops(&[(CI, &base)], &[(CI, &head)]).last(), Some(&"gate_workflow"), "{text}");
        // What else the file holds can change what that job is.
        assert_eq!(stops(&[(CI, &head)], &[(CI, &of(text, "test"))]), ["gate_workflow"], "{text}");
        assert_eq!(stops(&[(CI, &head)], &[(CI, &base)]), NONE, "{text}");
    }
    let found = measured(&[(CI, &of("    env:\n      A: \"x\n   y\"", "make"))]);
    assert_eq!(found.more["gate_workflow"].iter().map(|item| item.line).collect::<Vec<_>>(), [3]);
    // All jobs stand in brackets, or elsewhere. Without a job there is nothing to find.
    let added = |text: &str| stops(&[("README.md", "x\n")], &[(CI, text)]);
    assert_eq!(added("on: push\njobs: {\na: {name: Slopgate, steps: []}}\n"), ["gate_workflow"]);
    assert_eq!(added("on: push\njobs: *a\n"), ["gate_workflow"]);
    let open = "on: push\njobs: {\na: {steps: []}}\n";
    assert_eq!(stops(&[(CI, open)], &[(CI, &open.replace("[]", "[x]"))]), ["gate_workflow"]);
    let found = measured(&[(CI, open)]);
    assert_eq!(found.more["gate_workflow"].iter().map(|item| item.line).collect::<Vec<_>>(), [2]);
    assert_eq!(added("on: push\njobs: {}\n"), NONE);
    assert_eq!(added("on: push\njobs: # a: {\n  b: # c: *d\n    steps: []\n"), NONE);
    assert_eq!(added("on: push\nenv: {\nA: b}\njobs:\n  a:\n    steps: []\n"), NONE);
    let hidden = "    env:\n      A: \"x\n   y\"\n";
    assert_eq!(stops(&[(CI, &of("", "make"))], &[(CI, &of(&format!("{hidden}{name}"), "make"))]), ["gate_workflow"]);
    // The texts and the brackets of ordinary workflows.
    for text in [
        "    needs: [\n      a,\n      b\n    ]\n    name: b",
        "    if: a == 'b' &&\n      \"c\" == d\n    name: b",
        "    if: ${{ a && 'b' }} # \"\n    name: it's [b",
        "    name: \"a # b\"\n    if: !a || '{'",
        "    steps:\n      - run: |\n          echo \"a\n\n          b {\n          'c\n    name: b",
        "    steps:\n      - run: >-\n          echo \"a\n      # \"\n      - \"b\"\n    name: b",
        "    steps:\n      - |\n        echo \"a\n    name: b",
        "    steps:\n      - run: echo it's \"a\n          '\n        env:\n          A: b\n    name: b",
        "    env:\n      A: \"x\n        y\"\n      B: 'a\\'\n    name: b",
        "    env: {A: \"b]\", 'B': 'c''}', C: [d, {e: f}], G: h:\"i, H: a#b, I: b&c}\n    name: b",
        "    env:\n      A: bbbbbb-c\n        \"d\n      B: bbbbbb - c\n        \"d\n      C: -b\n        'd\n    name: b",
        "    env:\n      A: b\":\"c\n      B: b, 'c\n    name: b",
        "    env: &a\n      A: 'b: '\n      B: \"\\\"\"\n      C: a:\"b\n    name: b",
        "    env:\n      A:\n        b \"c\n        \"d\n    name: b",
        "    env:\n      A: \"x\ny\"\n    name: b",
        "    env: [a # , \"\n      , b]\n    name: b",
        "    env: [a\n          \"b, c\n          'd, \"e\n          f\"]\n    name: b",
    ] {
        assert_eq!(stops(&[(CI, &of("", "make"))], &[(CI, &of(text, "make"))]), NONE, "{text}");
    }
}

#[test]
fn a_workflow_outside_its_folder_is_none() {
    let text = "on: push\njobs:\n  test:\n    name: slop${{ inputs.x }}\n    steps:\n      - run: slopgate\n";
    assert_eq!(keys(&measured(&[("docs/a.yml", text)]), "gate_workflow").len(), 0);
}

#[test]
fn a_job_with_the_name_of_the_gate_in_another_case_counts() {
    let found = |job: &str| {
        let text = format!("name: Slopgate docs\non: push\njobs:\n  test:\n    steps: []\n  {job}\n    steps: []\n");
        let found = measured(&[(".github/workflows/a.yml", &text)]);
        found.all("gate_workflow").iter().map(|item| item.line).collect::<Vec<_>>()
    };
    assert_eq!(found("Slopgate:"), [6]);
    assert_eq!(found("\"SLOPGATE\":"), [6]);
    assert_eq!(found("a:\n    name: 'SlopGate' # x"), [7]);
    assert_eq!(found("a:\n    name: Slop${{ inputs.x }}"), [7]);
    for job in ["a:", "Slopgate:\n    name: other", "a:\n    name: Slopgate docs", "a:\n    if: Slopgate"] {
        assert_eq!(found(job), [0; 0], "{job}");
    }
}

#[test]
fn an_edit_of_a_manifest_that_nobody_can_read_counts() {
    let text = |name: &str| format!("{{\"dependencies\": {{\"{name}\": \"1\"}},}}\n");
    let of = |text: &str| measured(&[("web/package.json", text), ("a.py", "x = 1\n")]);
    let base = of(&text("a"));
    assert_eq!(keys(&base, "unmeasured_files"), ["web/package.json: cannot be read"]);
    assert_eq!(failing(&base, &of(&text("b"))), ["unmeasured_files"]);
    assert_eq!(failing(&base, &of(&text("a"))), [""; 0]);
    assert_eq!(failing(&base, &of("{}\n")), [""; 0]);
}
