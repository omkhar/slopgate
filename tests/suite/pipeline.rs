use std::collections::BTreeSet;

use slopgate::{
    Tools,
    gate::{compare, one_line},
    measure,
};

use crate::common::{Files, GATE_ACTION, NO_BASE, Repo, code, failing, keys, measured, path_text, stderr, stdout};
use crate::gate::APP;

const TODO: &str = "# TODO: handle errors\n";

fn base() -> Repo {
    Repo::new(&[("app.py", APP), ("requirements.txt", "requests==2.0\n")])
}

fn with_todo(repo: &Repo, message: &str) {
    repo.commit(&[("app.py", &format!("{APP}{TODO}"))], message);
}

#[test]
fn ci_fails_a_pull_request_that_adds_slop() {
    let repo = base();
    with_todo(&repo, "change");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 1, "{}", stderr(&out));
    assert!(stdout(&out).contains("`todo_markers` app.py: # TODO: handle errors"));
    assert!(!stdout(&out).contains("::warning"), "annotations are for GitHub Actions only");
    assert!(!stdout(&out).contains("Note:"), "no analyser was asked for, so none failed");
    assert!(stdout(&out).contains("Remove the new items, or add a `Slopgate-Allow: <metric> <reason>` trailer"));
    repo.commit(&[("app.py", APP)], "undo");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 0);
    assert!(!stdout(&out).contains("Remove the new items"), "a change that passes needs no advice");
    assert!(std::fs::read_to_string(repo.summary()).expect("the summary is written").contains("## slopgate"));
}

#[test]
fn ci_marks_each_new_item_on_its_line_in_github_actions() {
    let repo = base();
    let files: Files = &[
        ("app.py", &format!("{APP}{TODO}")),
        ("a,b:c.py", "# TODO 100% \n"),
        ("requirements.txt", "requests==2.0\nleft-pad\n"),
    ];
    repo.commit(files, "change");
    let env =
        [("SLOPGATE_BASE", repo.base_sha.as_str()), ("GITHUB_EVENT_NAME", "pull_request"), ("GITHUB_ACTIONS", "true")];
    let out = stdout(&repo.run(&["ci"], &env));
    assert!(
        out.contains("::warning file=app.py,line=13,title=slopgate::new todo_markers: app.py: # TODO: handle errors"),
        "{out}"
    );
    assert!(
        out.contains("::warning file=a%2Cb%3Ac.py,line=1,title=slopgate::new todo_markers: a,b:c.py: # TODO 100%25"),
        "{out}"
    );
    assert!(out.contains("`dependencies` requirements.txt: pip:left-pad"));
    assert_eq!(out.matches("::warning").count(), 2, "an item without a line is not marked");
}

#[test]
fn trailers() {
    let cases = [
        ("Slopgate-Allow: todo_markers tracked in the issue list", 0, false),
        ("Slopgate-Allow: dependencies wrong metric", 1, false),
        ("Slopgate-Allow: duplicate_lines, todo_markers both of them", 0, false),
        ("Slopgate-Allow: duplicate_lines,todo_markers", 1, true),
        ("Slopgate-Allow: todo_markers", 1, true),
        ("Slopgate-Allow: TODO_Markers shouting", 0, false),
        ("slopgate-allow: todo_markers lower case key", 0, false),
        ("Slopgate-Allow: dependencies the todo_markers reason is not a metric list", 1, false),
        ("Slopgate-Allow: because todo_markers", 1, false),
        ("Slopgate-Allow:", 1, false),
        ("Fixes: todo_markers", 1, false),
        ("Slopgate-Allow: dependencies todo_markers are both needed", 1, false),
        ("Slopgate-Allow: dependencies, todo_markers, see the issue", 0, false),
        ("Slopgate-Allow: dependencies , todo_markers for the port", 1, false),
        ("Slopgate-Allow: , todo_markers for the port", 0, false),
        ("Slopgate-Allow: todo_markers \u{200b}", 1, true),
        ("Slopgate-Allow: todo_markers \u{200b} \u{2060}\u{fe0f} \u{3164} \u{2800}\u{ad}", 1, true),
        ("Slopgate-Allow: todo_markers \u{200b} \u{feff}see the issue", 0, false),
        ("Slopgate-Allow: todo_markers \u{8bf7}\u{53c2}\u{9605}", 0, false),
        ("Slopgate-Allow: todo_markers \u{1f44d}\u{fe0f}", 0, false),
        ("Slopgate-Allow: todo_markers #7", 0, false),
        ("Slopgate-Allow: todo_markers ...", 0, false),
    ];
    for (trailer, expected, without_reason) in cases {
        let repo = base();
        with_todo(&repo, &format!("change\n\n{trailer}"));
        repo.commit(&[("note.py", "pass\n")], "more");
        let out = repo.ci(&repo.base_sha, "pull_request");
        assert_eq!(code(&out), expected, "{trailer}");
        assert_eq!(stdout(&out).contains("trailer without a reason was ignored"), without_reason, "{trailer}");
    }
}

#[test]
fn a_pull_request_without_a_base_fails_and_a_push_reports() {
    let repo = base();
    with_todo(&repo, "change");
    for event in ["pull_request", "merge_group"] {
        let out = repo.ci("", event);
        assert_eq!(code(&out), 2);
        assert!(stderr(&out).contains("no base commit"));
    }
    let out = repo.ci("", "push");
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("| todo_markers | 1 | 1 | +0 | ok |"));
}

#[test]
fn a_missing_base_commit_says_what_to_do() {
    let repo = base();
    repo.commit(&[("note.py", "pass\n")], "change");
    let out = repo.ci(NO_BASE, "pull_request");
    assert_eq!(code(&out), 2);
    assert_eq!(stderr(&out).trim(), format!("slopgate: base commit {NO_BASE} is missing; fetch-depth: 0 is needed"));
}

#[test]
fn a_broken_base_manifest_does_not_block_the_fix() {
    let repo = Repo::new(&[("package.json", "{bad"), ("a.py", "x = 1\n")]);
    repo.commit(&[("package.json", "{}")], "fix");
    assert_eq!(code(&repo.ci(&repo.base_sha, "pull_request")), 0);
}

/// Check out the merge commit of a pull request after the base branch moved on.
fn merge(pull_request: (Files, &str), main_commits: &[(Files, &str)]) -> Repo {
    let repo = base();
    repo.git(&["checkout", "-q", "-b", "pr"]);
    repo.commit(pull_request.0, pull_request.1);
    repo.git(&["checkout", "-q", "main"]);
    for (files, message) in main_commits {
        repo.commit(files, message);
    }
    repo.git(&["checkout", "-q", "-b", "merge"]);
    repo.git(&["merge", "-q", "--no-ff", "pr", "-m", "Merge pr"]);
    repo
}

#[test]
fn the_first_parent_of_a_merge_commit_is_the_base() {
    let moved = format!("{APP}# TODO from main\n");
    let repo = merge((&[("w.py", "w = 1\n")], "clean"), &[(&[("app.py", &moved)], "main moved")]);
    assert_eq!(code(&repo.ci(&repo.base_sha, "pull_request")), 0); // the payload base is stale
    assert_eq!(code(&repo.ci(&repo.git(&["rev-parse", "HEAD^1"]), "pull_request")), 0);
    assert!(repo.git(&["worktree", "list"]).lines().count() == 1, "the checkout of the base is removed");
}

#[test]
fn trailers_come_from_the_pull_request_and_not_from_the_base_branch() {
    let requirements: Files = &[("requirements.txt", "requests==2.0\nleft-pad==1.0\n")];
    let on_main: Files = &[("note.py", "pass\n")];
    let repo = merge((requirements, "adds a dependency"), &[(on_main, "main\n\nSlopgate-Allow: dependencies on main")]);
    assert_eq!(code(&repo.ci(&repo.base_sha, "pull_request")), 1);
    let repo = merge((requirements, "adds one\n\nSlopgate-Allow: dependencies needed"), &[]);
    assert_eq!(code(&repo.ci(&repo.base_sha, "pull_request")), 0);
}

const GO: Files = &[
    ("go.mod", "module example.invalid/x\n"),
    ("cmd/main.go", "package main\n\nfunc main() {}\n\nfunc dead() {}\n\nfunc alsoDead() {}\n"),
    ("cmd/main_test.go", "package main\n\nfunc helper() {}\n"),
    ("tool.py", "def unused():\n    pass\n"),
];

#[test]
fn an_analyser_replaces_the_name_matching_for_its_language() {
    let repo = Repo::new(GO);
    let by_name = ["cmd/main.go: alsoDead", "cmd/main.go: dead", "tool.py: unused"];
    assert_eq!(keys(&repo.measure(), "orphan_definitions"), by_name);
    assert!(repo.measure().failed_tools.is_empty(), "no analyser was asked for, so none failed");

    let found = "cmd/main.go:5:6: unreachable func: dead\ncmd/main_test.go:3:6: unreachable func: helper\nnoise";
    let tools = Tools { deadcode: Some(repo.fake_tool("deadcode", found, 0)), vulture: None };
    let head = measure(&repo.root, &tools).expect("the checkout is measured");
    assert_eq!(keys(&head, "orphan_definitions"), ["cmd/main.go: dead", "tool.py: unused"]);
    assert_eq!(head.of("orphan_definitions")[0].line, 5);

    let found = "tool.py:1: unused function 'unused' (60% confidence)\ntool.py:3: unused variable 'x' (60% confidence)";
    let tools = Tools { deadcode: None, vulture: Some(repo.fake_tool("vulture", found, 3)) };
    let head = measure(&repo.root, &tools).expect("the checkout is measured");
    assert_eq!(keys(&head, "orphan_definitions"), by_name);
    assert!(head.failed_tools.is_empty());
}

#[test]
fn deadcode_runs_without_cgo_in_each_module_that_has_code() {
    let repo = Repo::new(&[
        ("engine/go.mod", "module x\n"),
        ("engine/a.go", "package a\n"),
        ("tools/go.mod", "module t\n"),
        ("a.go", "package b\n"),
        ("x.yml", "a: 1\n"),
    ]);
    let tool =
        repo.script("deadcode", "echo \"a.go:1:1: unreachable func: in-$(basename \"$PWD\")-cgo-$CGO_ENABLED-$1\"");
    let head = measure(&repo.root, &Tools { deadcode: Some(tool), vulture: None }).expect("the checkout is measured");
    assert_eq!(keys(&head, "orphan_definitions"), ["engine/a.go: in-engine-cgo-0-./..."]);
    assert!(head.failed_tools.is_empty());
}

#[test]
fn a_file_name_is_not_read_as_an_option() {
    let repo = Repo::new(&[("--exclude=a.py", "x = 1\n"), ("a.py", "x = 1\n")]);
    let tool = repo.script("vulture", "echo \"$3:1: unused function 'after_$1'\"");
    let head = measure(&repo.root, &Tools { deadcode: None, vulture: Some(tool) }).expect("the checkout is measured");
    assert_eq!(keys(&head, "orphan_definitions"), ["a.py: after_--"]);
}

#[test]
fn an_analyser_that_fails_on_the_pull_request_alone_fails_the_gate() {
    let repo = Repo::new(GO);
    repo.commit(&[("broken.py", "def (:\n")], "a file that the analyser cannot read");
    let tool = path_text(&repo.script("vulture", "[ ! -f broken.py ]"));
    let env = [
        ("SLOPGATE_BASE", repo.base_sha.as_str()),
        ("GITHUB_EVENT_NAME", "pull_request"),
        ("SLOPGATE_VULTURE", tool.as_str()),
    ];
    let out = repo.run(&["ci"], &env);
    assert_eq!(code(&out), 70, "{}", stdout(&out));
    assert!(stderr(&out).contains("`vulture` ran on the base and fails on the pull request"), "{}", stderr(&out));
    assert!(repo.git(&["worktree", "list"]).lines().count() == 1, "the checkout of the base is removed");
}

#[test]
fn a_control_character_in_a_line_cannot_forge_a_workflow_command() {
    let repo = base();
    repo.commit(&[("a.py", "# TODO x\u{1}::error file=a.py::FORGED\u{1b}[31m\n")], "change");
    let out = stdout(&repo.ci(&repo.base_sha, "pull_request"));
    assert!(out.contains("- `todo_markers` a.py: # TODO x ::error file=a.py::FORGED [31m\n"), "{out:?}");
    assert!(!out.contains(['\r', '\u{1b}']));
    // The runner reads this form anywhere in a line.
    repo.commit(&[("b.py", "# TODO ##[error]x\n")], "change");
    let run = [("SLOPGATE_BASE", repo.base_sha.as_str()), ("GITHUB_ACTIONS", "true")];
    let old_form = stdout(&repo.run(&["ci"], &run));
    assert!(
        old_form.contains("- `todo_markers` b.py: # TODO # #[error]x\n") && !old_form.contains("##["),
        "{old_form}"
    );
    let summary = std::fs::read_to_string(repo.summary()).expect("the summary is written");
    assert!(!summary.contains(['\r', '\u{1b}']));
}

#[test]
fn an_analyser_that_fails_is_left_out_of_both_sides() {
    let repo = Repo::new(GO);
    let broken = Tools {
        deadcode: Some(repo.fake_tool("deadcode", "cmd/main.go:5:6: unreachable func: dead", 1)),
        vulture: None,
    };
    let head = measure(&repo.root, &broken).expect("the checkout is measured");
    assert_eq!(head.failed_tools, ["deadcode"]);
    assert_eq!(head.of("orphan_definitions").len(), 3, "the names are matched as if there were no analyser");
    let missing = Tools { deadcode: None, vulture: Some(repo.root.join("no-such-tool")) };
    assert_eq!(measure(&repo.root, &missing).expect("the checkout is measured").failed_tools, ["vulture"]);

    // The analyser that works stays: it finds nothing, so only the names of the other language are left.
    repo.commit(&[("note.py", "pass\n")], "change");
    let (bad, good) = (path_text(&repo.fake_tool("bad", "", 1)), path_text(&repo.fake_tool("good", "", 0)));
    for (failing, working, orphans) in
        [("SLOPGATE_DEADCODE", "SLOPGATE_VULTURE", 2), ("SLOPGATE_VULTURE", "SLOPGATE_DEADCODE", 1)]
    {
        let env = [
            ("SLOPGATE_BASE", repo.base_sha.as_str()),
            ("GITHUB_EVENT_NAME", "pull_request"),
            (failing, bad.as_str()),
            (working, good.as_str()),
        ];
        let out = repo.run(&["ci"], &env);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        let tool = failing.trim_start_matches("SLOPGATE_").to_lowercase();
        assert!(stdout(&out).contains(&format!("Note: `{tool}` could not run, so its language was matched by name.")));
        let row = format!("| orphan_definitions | {orphans} | {orphans} | +0 | ok |");
        assert!(stdout(&out).contains(&row), "{}", stdout(&out));
        assert_eq!(stdout(&out).matches("Note:").count(), 1);
    }
}

#[test]
fn replay_lists_what_each_commit_made_worse() {
    let repo = base();
    with_todo(&repo, "add a todo");
    repo.commit(&[("app.py", "run(1)\n")], "shrink");
    let out = stdout(&repo.run(&["replay", "."], &[]));
    let rows: Vec<&str> = out.lines().collect();
    assert_eq!(rows.len(), 2, "{out}");
    assert!(
        rows[0].contains(r#""subject":"add a todo""#) && rows[0].contains(r#""worse":{"todo_markers":1}"#),
        "{out}"
    );
    assert!(rows[0].contains(r#""better":{}"#) && rows[0].contains(r#""logic_lines":0"#), "{out}");
    assert!(rows[1].contains(r#""better":{"todo_markers":-1}"#) && rows[1].contains(r#""logic_lines":-10"#), "{out}");
    assert_eq!(stdout(&repo.run(&["replay", ".", "1"], &[])).lines().count(), 1);
    assert!(repo.git(&["worktree", "list"]).lines().count() == 1);
}

#[test]
fn command_line() {
    let repo = base();
    let out = stdout(&repo.run(&["measure"], &[]));
    for metric in slopgate::GATED {
        assert!(out.contains(&format!("\"{metric}\": ")), "{metric}");
    }
    assert!(out.contains("\"logic_lines\": 11") && out.contains("\"requirements.txt: pip:requests\""), "{out}");
    assert_eq!(stdout(&repo.run(&["measure", "."], &[])), out);
    for args in
        [&[][..], &["measure", "a", "b"], &["ci", "x"], &["replay"], &["replay", ".", "many"], &["same-workflow", "a"]]
    {
        let out = repo.run(args, &[]);
        assert_eq!(code(&out), 64, "{args:?}");
        assert!(stderr(&out).contains("slopgate measure [DIR]"));
    }
    let out = repo.run(&["measure", "/no/such/folder"], &[]);
    assert_eq!(code(&out), 70);
    assert!(stderr(&out).starts_with("slopgate: git ls-files -z failed"), "{}", stderr(&out));
}

#[test]
fn same_workflow() {
    let repo = base();
    let workflow = "jobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: omkhar/slopgate@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1\n";
    repo.write("a.yml", workflow);
    repo.write(
        "b.yml",
        &workflow
            .replace("@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa # v1", "@dddddddddddddddddddddddddddddddddddddddd # v2")
            .replace("ubuntu-24.04", "ubuntu-26.04-arm"),
    );
    repo.write("c.yml", &format!("{workflow}        continue-on-error: true\n"));
    assert_eq!(code(&repo.run(&["same-workflow", "a.yml", "b.yml"], &[])), 0);
    assert_eq!(code(&repo.run(&["same-workflow", "a.yml", "c.yml"], &[])), 1);
    let out = repo.run(&["same-workflow", "a.yml", "gone.yml"], &[]);
    assert_eq!(code(&out), 70);
    assert!(stderr(&out).starts_with("slopgate: gone.yml: "));
}

/// Runs when the analysers are installed; `SLOPGATE_REQUIRE_ANALYSERS` makes their absence a failure.
#[test]
fn the_real_analysers_find_dead_code() {
    let tools = Tools::from_env();
    if tools.deadcode.is_none() || tools.vulture.is_none() {
        assert!(std::env::var_os("SLOPGATE_REQUIRE_ANALYSERS").is_none(), "the analysers are not installed");
        return;
    }
    let repo = Repo::new(&[
        ("go.mod", "module example.invalid/fix\n\ngo 1.24\n"),
        (
            "cmd/app/main.go",
            "package main\n\nimport \"example.invalid/fix/lib\"\n\nfunc main() { lib.Used() }\n\nfunc deadMain() {}\n",
        ),
        (
            "lib/lib.go",
            "package lib\n\ntype T struct{}\n\nfunc Used() {}\n\nfunc Dead() {}\n\nfunc (T) DeadMethod() {}\n\nfunc OnlyTested() {}\n",
        ),
        ("lib/lib_test.go", "package lib\n\nimport \"testing\"\n\nfunc TestX(t *testing.T) { OnlyTested() }\n"),
        ("tool.py", "def unused():\n    pass\n\n\ndef used():\n    pass\n\n\nused()\n"),
        ("tests/test_tool.py", "import tool\n\n\ndef test_it():\n    tool.unused()\n"),
    ]);
    let head = measure(&repo.root, &tools).expect("the checkout is measured");
    assert!(head.failed_tools.is_empty(), "{:?}", head.failed_tools);
    assert_eq!(
        keys(&head, "orphan_definitions"),
        [
            "cmd/app/main.go: deadMain",
            "lib/lib.go: Dead",
            "lib/lib.go: OnlyTested",
            "lib/lib.go: T.DeadMethod",
            "tool.py: unused",
        ]
    );
}

#[test]
fn text_of_the_change_draws_nothing_in_the_summary() {
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    let mark = "| todo_markers | 0 | 0 | +0 | ok | <!-- `a` [b](c) @d https://e.example $$f$$ \u{2028}| x |";
    repo.commit(&[("a.py", &format!("x = 1  # TODO {mark}\n"))], "change");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert!(stdout(&out).contains("- `todo_markers` a.py: x = 1  # TODO | todo_markers |"), "{}", stdout(&out));
    let summary = std::fs::read_to_string(repo.summary()).expect("the summary is written");
    let line = summary.lines().find(|line| line.starts_with("- `todo_markers`")).expect("the item is listed");
    let shown = format!("a.py: x = 1  # TODO {mark}");
    assert_eq!(line, format!("- `todo_markers` `` {shown} ``"), "one text in a fence that it does not hold");
}

#[test]
fn a_file_with_another_name_is_compared_with_its_old_self() {
    let lines: String = (0..30).map(|n| format!("total = step_{n}(total)\n")).collect();
    let marked = format!("{lines}x = 1  # lgtm[x]\n");
    let script = "#!/bin/sh\nset -eu\npip install ruff\n";
    let test = format!("def test_a():\n    pass\n\ndef test_b():\n{}", lines.replace("total =", "    total ="));
    let base = [("a.py", marked.as_str()), ("tests/test_a.py", &test), ("ci.sh", script)];
    let run = |moves: &[(&str, &str)], files: Files| {
        let repo = Repo::new(&base);
        std::os::unix::fs::symlink("../x.py", repo.write("lib/y", "").with_file_name("l.py")).expect("a link is made");
        let start = repo.commit(&[("web/y", "")], "a link");
        for (old, new) in moves {
            repo.git(&["mv", old, new]);
        }
        repo.commit(files, "change");
        let out = repo.ci(&start, "pull_request");
        (code(&out), stdout(&out))
    };
    let moves = [("a.py", "lib/b.py"), ("tests/test_a.py", "tests/test_b.py"), ("ci.sh", "setup.sh")];
    let (code, text) = run(&moves, &[]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(run(&moves[..1], &[("lib/b.py", &marked.replace("x = 1 ", "y = 2 "))]).0, 0, "nearly the same");
    // What is new in the file is new, and so is a copy.
    let more = format!("{marked}y = 2  # codeql[y]\n");
    let (code, text) = run(&moves[..1], &[("lib/b.py", &more)]);
    assert!(
        code == 1 && text.contains("- `security_suppressions` lib/b.py: y = 2") && !text.contains("lgtm"),
        "{text}"
    );
    assert_eq!(run(&[], &[("setup.sh", script)]).0, 1, "a copy");
    // A link that moves points at another file, unless it stays in its folder.
    assert_eq!(run(&[("lib/l.py", "lib/m.py")], &[]).0, 0);
    let (code, text) = run(&[("lib/l.py", "web/l.py")], &[]);
    assert!(code == 1 && text.contains("- `unmeasured_files` web/l.py"), "{text}");
}

#[test]
fn a_file_with_another_name_has_the_same_uses_of_an_action() {
    let uses = |pins: &[&str]| -> String {
        let steps: String = pins.iter().map(|pin| format!("      - uses: b/a@{pin}\n")).collect();
        let rest: String = (0..40).map(|at| format!("      - run: make step-{at}\n")).collect();
        format!("on: push\njobs:\n  a:\n    steps:\n{steps}{rest}")
    };
    let pin = "1".repeat(40);
    let (alone, both) = (uses(&[&pin]), uses(&[&pin, "v4"]));
    for (after, code) in [(both.clone(), 0), (uses(&["v4", "v4"]), 1), (uses(&[&pin, "v5"]), 1)] {
        let repo = Repo::new(&[(".github/workflows/a.yml", &alone), (".github/workflows/b.yml", &both)]);
        repo.git(&["rm", "-q", "-r", ".github"]);
        repo.commit(&[(".github/workflows/c.yml", &after)], "another name");
        assert_eq!(self::code(&repo.ci(&repo.base_sha, "pull_request")), code, "{after}");
    }
}

#[test]
fn a_report_names_a_bounded_number_of_items() {
    let marks = "x = 1  # noqa\n".repeat(1001);
    let long = format!("x = 1  # TODO {}\n", "a".repeat(5000));
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    repo.commit(&[("a.py", &marks), ("b.py", &long)], "change");
    let out = repo.ci(&repo.base_sha, "pull_request");
    let text = stdout(&out);
    assert_eq!(code(&out), 1);
    assert!(text.contains("| suppressions | 0 | 1001 | +1001 | FAIL |"), "the verdict counts all");
    assert_eq!(text.lines().filter(|line| line.starts_with("- `suppressions` a.py")).count(), 1000);
    assert!(text.contains("- `suppressions` and 1 more\n"));
    assert!(text.lines().all(|line| line.len() < 1100));
}

#[test]
fn a_step_summary_stays_below_the_limit_of_github() {
    let marks = format!("x = 1  # noqa {}\n", "a".repeat(990)).repeat(200);
    let names: Vec<String> = (0..6).map(|n| format!("a{n}.yaml")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), marks.as_str())).collect();
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    repo.commit(&files, "change");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 1);
    let summary = std::fs::read_to_string(repo.summary()).expect("the summary is written");
    assert!((950_000..1 << 20).contains(&summary.len()), "{}", summary.len());
    let named = summary.lines().filter(|line| line.starts_with("- `suppressions` ` a")).count();
    assert!(summary.contains(&format!("\nand {} more\n", 1200 - named)), "{named}");
    assert!(summary.contains("Remove the new items"));
}

#[test]
fn a_comparison_does_not_read_the_settings_of_submodules() {
    let repo = Repo::new(&[("a.py", "x = 1\n"), (".gitmodules", "[submodule \"a\"\n")]);
    let set = |commit: &str| {
        repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},lib", commit.repeat(40))]);
        repo.git(&["commit", "-q", "-m", "a submodule"]);
        repo.git(&["rev-parse", "HEAD"]).trim().to_owned()
    };
    let base = set("1");
    set("2");
    let out = repo.ci(&base, "pull_request");
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    repo.commit(&[("a.py", "x = 1  # noqa\n")], "a mark");
    assert_eq!(code(&repo.ci(&base, "pull_request")), 1);
    repo.commit(&[("README.md", "x\n")], "allow\n\nSlopgate-Allow: suppressions the name is given");
    let out = repo.ci(&base, "pull_request");
    assert!(code(&out) == 0 && stdout(&out).contains("allowed by trailer"), "{}", stdout(&out));
}

#[test]
fn the_version_of_the_gate_goes_only_up_and_is_the_one_that_runs() {
    let own = env!("CARGO_PKG_VERSION");
    let (old, new) = ("a".repeat(40), "d".repeat(40));
    let folder = |commit: &str| format!("/w/_actions/omkhar/slopgate/{commit}");
    let pin = |commit: &str, version: &str| {
        format!("runs:\n  using: composite\n  steps:\n    - uses: omkhar/slopgate@{commit} # {version}\n")
    };
    let gate = |before: &str, commit: &str, version: &str, folder: &str| {
        let repo = Repo::new(&[(GATE_ACTION, &pin(&old, before)), ("a.yml", "x\n")]);
        repo.commit(&[(GATE_ACTION, &pin(commit, version))], "bump");
        let env = [("SLOPGATE_BASE", &*repo.base_sha), ("GITHUB_ACTION_PATH", folder)];
        let out = repo.run(&["ci"], &env);
        (code(&out), stdout(&out))
    };
    for (before, version) in
        [("v2.10.0", "v2.9.9"), ("v3.0.0", "v2.9.9"), ("2.4.1", "v2.4.0"), ("v2.4.0", "v2.x"), ("v3", "v2")]
    {
        for commit in [&old, &new] {
            let (code, text) = gate(before, commit, version, "");
            assert!(
                code == 1 && text.contains("the version of the gate goes down or is not known"),
                "{version}: {text}"
            );
        }
    }
    for (before, version) in [("v2.9.9", "v2.10.0"), ("v2.4.0", "v3"), ("v2", "v2.4.0"), ("v2", "v2")] {
        assert_eq!(gate(before, &new, version, "").0, 0, "{before} {version}");
    }
    // The gate that runs knows its own version, and not that of another commit.
    let major = format!("v{}", own.split('.').next().expect("a number"));
    for (version, commit, expected) in [
        (&*format!("v{own}"), &new, 0),
        (&major, &new, 0),
        ("v99.0.0", &new, 1),
        ("v2.40.0", &new, 1),
        ("v99.0.0", &old, 0),
    ] {
        for end in ["", "/"] {
            assert_eq!(gate("v1.0.0", &new, version, &(folder(commit) + end)).0, expected, "{version}");
        }
    }
    // A comment that was false before asks nothing, and one that gets false at the same commit does.
    let own = format!("v{own}");
    for (before, version, expected) in [
        ("v99.0.0", "v99.0.0", 0),
        ("v99.0.0", &*own, 0),
        (&*own, "v99.0.0", 1),
        (&*own, "v0.1.0", 1),
        (&*own, &*own, 0),
    ] {
        assert_eq!(gate(before, &old, version, &folder(&old)).0, expected, "{before} {version}");
    }
    // A false comment in the base still names an old version, so another use cannot move beside it.
    let use_of = |commit: &str| format!("jobs:\n  a:\n    steps:\n      - uses: omkhar/slopgate@{commit} # v2.5.0\n");
    let name = ".github/workflows/o.yml";
    for running in [&old, &new] {
        let repo = Repo::new(&[(GATE_ACTION, &pin(&old, &own)), (name, &use_of(&old))]);
        repo.commit(&[(name, &use_of(&new))], "move");
        let env = [("SLOPGATE_BASE", &*repo.base_sha), ("GITHUB_ACTION_PATH", &folder(running))];
        let out = repo.run(&["ci"], &env);
        assert!(code(&out) == 1 && stdout(&out).contains("its version is not new"), "{}", stdout(&out));
    }
    // One of two uses cannot go down beside the other.
    let two = |version: &str| {
        let line = |version: &str| format!("  - uses: omkhar/slopgate@{old} # {version}\n");
        measured(&[("b/action.yml", &format!("steps:\n{}{}", line("v2.4.0"), line(version)))])
    };
    assert_eq!(failing(&two("v2.4.0"), &two("v2.1.0")), ["dependencies"]);
    assert_eq!(failing(&two("v2.4.0"), &two("v2.5.0")), [""; 0]);
    assert_eq!(failing(&two("v2.5.0"), &two("v2.4.0")), ["dependencies"]);
    // Each file is compared with itself, and another action may go back.
    let other = |version: &str| pin(&old, version).replace("omkhar/slopgate", "b/a");
    let side = |one: &str, two: &str, three: &str| {
        let files = [(GATE_ACTION, pin(&old, one)), ("b/action.yml", pin(&old, two)), ("c/action.yml", other(three))];
        measured(&files.each_ref().map(|(name, text)| (*name, text.as_str())))
    };
    assert_eq!(failing(&side("v2.4.0", "v2.0.0", "v2"), &side("v2.4.0", "v2.1.0", "v1")), [""; 0]);
    assert_eq!(failing(&side("v2.4.0", "v2.1.0", "v2"), &side("v2.4.0", "v2.0.0", "v2")), ["dependencies"]);
    // The first use of the gate in the file stands for all.
    let steps = |version: &str| {
        let gate = format!("  - uses: omkhar/slopgate@{old} # {version}\n");
        measured(&[("b/action.yml", &format!("steps:\n  - uses: b/a@{old} # v1\n{gate}{gate}"))])
    };
    let found = compare(&steps("v2.4.0"), &steps("v2.1.0"), &BTreeSet::new(), &["dependencies"]).new;
    assert_eq!(found.iter().map(|(_, item)| item.line).collect::<Vec<_>>(), [3]);
}

#[test]
fn the_base_holds_a_pointer_of_git_lfs_as_the_checkout_does() {
    let pointer = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 9\n", "a".repeat(64));
    let repo = Repo::new(&[("run.sh", &pointer)]);
    // A stand-in for the filter of Git LFS, under another name because a real one can be installed. It gets the text unless the variable is set.
    let filter = r#"test "$GIT_LFS_SKIP_SMUDGE" = 1 && exec cat; cat >/dev/null; echo echo"#;
    repo.git(&["config", "filter.stub.smudge", &repo.script("smudge", filter).display().to_string()]);
    repo.write(".git/info/attributes", "*.sh filter=stub\n");
    repo.commit(&[("README.md", "x\n")], "docs");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
}

#[test]
fn an_error_is_one_line_without_a_command() {
    let error = "git failed:\n::error file=a.py::x\r\n  ::stop-commands::t0ken\n##[error]x\u{85}::add-mask::a";
    let line = one_line(error);
    assert!(line.starts_with("git failed: ::error") && line.contains("::stop-commands::t0ken"), "{line}");
    assert!(!line.contains(char::is_control) && !line.contains("##["), "{line}");
    // git repeats the name of the folder.
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    let out = repo.run(&["measure", "no\n::error::x\n##[error]y"], &[]);
    assert_eq!(code(&out), 70);
    let text = stderr(&out);
    assert!(text.lines().count() == 1 && text.contains("::error::x") && !text.contains("##["), "{text}");
}

#[test]
fn a_file_with_the_name_of_a_revision_changes_nothing() {
    let repo = Repo::new(&[("a.py", "x = 1\n")]);
    let start = repo.commit(&[("HEAD", "x\n")], "a file");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    repo.commit(&[("a.py", "x = 1  # noqa\n"), (&start, "x\n")], "a mark");
    let out = repo.ci(&start, "pull_request");
    assert_eq!(code(&out), 1);
    assert!(stdout(&out).contains("- `suppressions` a.py"), "{}", stdout(&out));
    let out = repo.ci(&start, "push");
    assert_eq!(code(&out), 1);
}

#[test]
fn very_many_files_can_get_other_names() {
    let texts: Vec<(String, String)> =
        (0..1200).map(|n| (format!("a/f{n}.py"), format!("a{n} = {n}  # lgtm[{n}]\n"))).collect();
    let files: Vec<(&str, &str)> = texts.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let repo = Repo::new(&files);
    repo.git(&["mv", "a", "b"]);
    repo.commit(&[], "change");
    let out = repo.ci(&repo.base_sha, "pull_request");
    assert_eq!(code(&out), 0, "{}", stdout(&out));
    repo.commit(&[("b/f7.py", "a7 = 7  # lgtm[8]\n")], "change");
    assert_eq!(code(&repo.ci(&repo.base_sha, "pull_request")), 1);
}
