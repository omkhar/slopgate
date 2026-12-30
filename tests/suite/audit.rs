//! The daily audit, `tools/audit.sh`, against a stand-in for `gh`.

use std::path::Path;
use std::process::{Command, Output};

use crate::common::{Repo, code, stderr, stdout};

const WORKFLOW: &str = "consumer/slopgate.yml";
const ACTION: &str = "consumer/action.yml";
const WORKFLOW_ONLY: &str = "consumer/workflow-only.yml";
const FOLDER: &str = ".github/actions/slopgate";

/// A clone of main with a version for each case.
struct Audit {
    repo: Repo,
    script: String,
    too_old: String,
    oldest: String,
    first_with_action: String,
    unsupported: String,
}

/// What the API answers for a gated repository. `None` is an error.
#[derive(Clone)]
struct Gate {
    workflow: Option<String>,
    mode: &'static str,
    /// The files in the archive that a runner downloads.
    files: Vec<(String, String)>,
}

fn source(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).expect("the file is in this repository")
}

/// The commit that a template pins for an action.
fn pinned(template: &str, action: &str) -> String {
    let text = source(template);
    text.split_once(&format!("{action}@")).expect("the template uses the action").1[..40].to_owned()
}

/// The template with another version of slopgate.
fn at(template: &str, version: &str) -> Option<String> {
    Some(source(template).replace(&pinned(template, "omkhar/slopgate"), version))
}

fn workflow_only(version: &str) -> Gate {
    Gate { workflow: at(WORKFLOW_ONLY, version), mode: "100644", files: Vec::new() }
}

fn with_action(version: &str) -> Gate {
    let action = at(ACTION, version).expect("an action");
    Gate { workflow: Some(source(WORKFLOW)), mode: "100644", files: vec![(format!("{FOLDER}/action.yml"), action)] }
}

fn audit() -> Audit {
    let repo = Repo::new(&[("a", "too old")]);
    let templates = [WORKFLOW, ACTION, WORKFLOW_ONLY].map(|name| (name, source(name)));
    let oldest = repo.commit(&templates.each_ref().map(|(name, text)| (*name, text.as_str())), "oldest");
    let first_with_action = repo.commit(&[("a", "action")], "action");
    repo.commit(&[("a", "later")], "later");
    repo.git(&["checkout", "-q", "-b", "side"]);
    let unsupported = repo.commit(&[("a", "side")], "side");
    repo.git(&["checkout", "-q", "main"]);
    let script = source("tools/audit.sh").lines().fold(String::new(), |script, line| {
        let line = match line.split_once('=') {
            Some(("oldest", _)) => format!("oldest={oldest}"),
            Some(("oldest_for_action", _)) => format!("oldest_for_action={first_with_action}"),
            _ => line.to_owned(),
        };
        script + &line + "\n"
    });
    Audit { too_old: repo.base_sha.clone(), repo, script, oldest, first_with_action, unsupported }
}

impl Audit {
    fn run(&self, gate: &Gate, repositories: &str) -> Output {
        let workflow = gate.workflow.as_ref().map_or_else(
            || "fail".to_owned(),
            |text| format!("cat '{}'", self.repo.write(".git/workflow", text).display()),
        );
        let (mode, release) = (gate.mode, pinned(ACTION, "actions/checkout"));
        let gated = Repo::new(&[("README.md", "gated")]);
        for (name, text) in &gate.files {
            match text.strip_prefix("link to ") {
                Some(target) => {
                    std::fs::create_dir_all(gated.root.join(name).parent().expect("a folder")).expect("it is made");
                    std::os::unix::fs::symlink(target, gated.root.join(name)).expect("the link is made");
                }
                None => _ = gated.write(name, text),
            }
        }
        gated.commit(&[], "files");
        let archive = self.repo.root.join(".git/archive").display().to_string();
        let gated_root = gated.root.display().to_string();
        gated.git(&["archive", "--format=tar.gz", "--prefix=o-gated-c0ffee/", "-o", &archive, "HEAD"]);
        self.repo.script(
            "bin/gh",
            &format!(
                r#"fail() {{ echo "no answer for $path" >&2; exit 1; }}
path=$2
case "$path" in
repos/o/gone | repos/o/partial/git/*) fail ;;
repos/actions/checkout/commits/tags/v*) echo {release} ;;
repos/o/one | repos/o/two | repos/o/partial) echo trunk ;;
*/commits/heads/trunk) echo c0ffee ;;
*/git/trees/c0ffee?recursive=1)
  printf '{{"tree":[{{"path":"x/.github/workflows/slopgate.yml","mode":"100644"}},{{"path":".github/workflows/slopgate.yml","mode":"%s"}}]}}' {mode} | jq -r "$4" ;;
*/contents/.github/workflows/slopgate.yml?ref=c0ffee) {workflow} ;;
*/contents/{FOLDER}?ref=c0ffee)
  git -C '{gated_root}' ls-tree HEAD:{FOLDER} | sed -E 's/^100644 blob [^\t]+/file/; s/^120000 blob [^\t]+/symlink/; s/^040000 tree [^\t]+/dir/' |
    jq -Rn '[inputs | split("\t") | {{type: .[0], name: .[1]}}]' | jq -r "$4" ;;
*/tarball/c0ffee) cat '{archive}' ;;
*/contents/{FOLDER}/action.yml?ref=c0ffee) git -C '{gated_root}' show HEAD:{FOLDER}/action.yml ;;
*) fail ;;
esac"#
            ),
        );
        let script = self.repo.script("audit.sh", "");
        std::fs::write(&script, &self.script).expect("the script is written");
        let path = format!("{}:{}", self.repo.root.join(".git/bin").display(), std::env::var("PATH").expect("a PATH"));
        // A file that was just written cannot be executed while another thread forks; a shell can read it.
        let mut command = Command::new("bash");
        command.arg(script).arg(env!("CARGO_BIN_EXE_slopgate")).current_dir(&self.repo.root).env("PATH", path);
        command.env("GITHUB_REPOSITORY_OWNER", "o").env("REPOSITORIES", repositories).output().expect("the audit runs")
    }
}

#[test]
fn the_audit_accepts_each_complete_form_with_a_supported_version() {
    let audit = audit();
    let head = audit.repo.git(&["rev-parse", "HEAD"]);
    let gates =
        [workflow_only(&audit.oldest), workflow_only(&head), with_action(&audit.first_with_action), with_action(&head)];
    // A gated repository can have other line ends, more blanks before a comment and another known runner.
    let crlf = |gate: &Gate| edited(gate, "\n", "\r\n");
    let mut other = crlf(&edited(&gates[0], "ubuntu-24.04", "ubuntu-latest"));
    other = edited(&other, " # v", "  # v");
    let gates = [&gates[..], &[other, crlf(&gates[2])]].concat();
    for gate in gates {
        let out = audit.run(&gate, "one two");
        assert_eq!(code(&out), 0, "{:?}: {}", gate.files, stdout(&out));
        assert_eq!(stdout(&out), "repository 1: intact\nrepository 2: intact\n");
    }
}

/// The gate with one change to the text that pins the versions.
fn edited(gate: &Gate, from: &str, to: &str) -> Gate {
    let mut gate = gate.clone();
    let text = match gate.files.first_mut() {
        Some((_, text)) => text,
        None => gate.workflow.as_mut().expect("a workflow"),
    };
    assert!(text.contains(from), "{from}");
    *text = text.replace(from, to);
    gate
}

#[test]
fn a_release_that_is_two_weeks_old_is_the_oldest_that_the_audit_accepts() {
    let audit = audit();
    let head = audit.repo.git(&["rev-parse", "HEAD"]);
    let tag = |name: &str, commit: &str, days: u64| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a time").as_secs();
        let mut git = Command::new("git");
        git.arg("-C").arg(&audit.repo.root).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"]);
        git.env("GIT_COMMITTER_DATE", format!("{} +0000", now - days * 86_400));
        assert!(git.args(["tag", "-a", "-m", "x", name, commit]).status().expect("git runs").success());
    };
    let accepts = |gate: &Gate| code(&audit.run(gate, "one")) == 0;
    let (form, action) = (workflow_only(&audit.oldest), with_action(&audit.first_with_action));
    tag("v2.9.0", &audit.first_with_action, 30);
    tag("v2.10.0", &head, 13);
    tag("v3.0.0", &audit.unsupported, 30);
    tag("v2.12.0-rc1", &head, 30);
    assert!(accepts(&action) && !accepts(&form), "a new release is not due, and one beside main never is");
    tag("v2.11.0", &head, 15);
    assert!(!accepts(&action) && accepts(&with_action(&head)) && accepts(&workflow_only(&head)));
}

#[test]
fn the_audit_refuses_any_other_gate() {
    let audit = audit();
    let old = workflow_only(&audit.oldest);
    let new = with_action(&audit.first_with_action);
    let release = pinned(ACTION, "actions/checkout");
    let workflow = |text: &str| Gate { workflow: Some(text.to_owned()), ..new.clone() };
    let and = |name: &str, text: &str| {
        let mut gate = new.clone();
        gate.files.push((name.to_owned(), text.to_owned()));
        gate
    };
    let link = |name: &str, target: &str| {
        let mut gate = and(name, &format!("link to {target}"));
        gate.files[0].0 = "elsewhere/action.yml".to_owned();
        gate
    };
    let mut cases = vec![
        ("no workflow", Gate { workflow: None, ..new.clone() }),
        ("an empty workflow", workflow("")),
        ("a workflow that is a link", Gate { mode: "120000", ..old.clone() }),
        ("a changed call of the action", workflow(&format!("{}        if: false\n", source(WORKFLOW)))),
        ("no runner", workflow(&source(WORKFLOW).replace(" ubuntu-24.04", ""))),
        ("a version before the oldest", workflow_only(&audit.too_old)),
        ("an action before the first that is guarded", with_action(&audit.oldest)),
        ("no action", Gate { files: Vec::new(), ..new.clone() }),
        ("a second file", and(".github/actions/slopgate/action.yaml", "runs: {}\n")),
        ("a folder in the folder", and(".github/actions/slopgate/more/action.yml", "runs: {}\n")),
        ("a second file that the archive leaves out", {
            let mut gate = and(".github/actions/slopgate/action.yaml", "runs: {}\n");
            gate.files.push((".gitattributes".to_owned(), "*.yaml export-ignore\n".to_owned()));
            gate
        }),
        ("an action that is a link", link(".github/actions/slopgate/action.yml", "../../../elsewhere/action.yml")),
        ("a folder that is a link", link(".github/actions/slopgate", "../../elsewhere")),
        ("an action that the archive leaves out", and(".gitattributes", "action.yml export-ignore\n")),
        ("a folder that the archive leaves out", and(".gitattributes", ".github/actions export-ignore\n")),
        ("an action that the archive gives other line ends", and(".gitattributes", "action.yml eol=crlf\n")),
        ("an action that is in the archive only in a deeper folder", {
            let mut gate = and(".gitattributes", "/.github/actions/slopgate export-ignore\n");
            gate.files.push((format!("x/{FOLDER}/action.yml"), gate.files[0].1.clone()));
            gate
        }),
        ("an action that the archive rewrites", {
            // The archive of this commit is the template. The archive of another commit need not be.
            let mut gate = and(".gitattributes", "action.yml export-subst\n");
            gate.files[0].1 = gate.files[0].1.replace(" # v2", "$Format:%x20%x23$ v2");
            gate
        }),
    ];
    for gate in [&old, &new] {
        cases.extend([
            ("another line", edited(gate, "persist-credentials: false", "persist-credentials: true")),
            ("no version of checkout", edited(gate, &format!("@{release}"), "")),
            ("a version of checkout that is no release", edited(gate, &release, &"b".repeat(40))),
            ("a version of checkout without a comment", edited(gate, " # v7", " #7")),
        ]);
    }
    for version in [&audit.unsupported, &"e".repeat(40)] {
        cases.extend([("a version", workflow_only(version)), ("a version in the action", with_action(version))]);
    }
    for (name, gate) in cases {
        let out = audit.run(&gate, "one");
        assert_eq!(code(&out), 1, "{name}: {}", stdout(&out));
        assert!(stdout(&out).starts_with("::error::repository 1: "), "{name}");
    }
    assert_eq!(code(&audit.run(&new, "")), 1, "an empty list checks nothing");
}

#[test]
fn a_repository_that_cannot_be_read_fails_without_its_name() {
    let audit = audit();
    for name in ["gone", "partial"] {
        let out = audit.run(&with_action(&audit.first_with_action), &format!("one {name}"));
        assert_eq!(code(&out), 1);
        assert!(stdout(&out).contains("repository 1: intact\n::error::repository 2: "), "{}", stdout(&out));
        assert!(!format!("{}{}", stdout(&out), stderr(&out)).contains(name));
    }
}

#[test]
fn the_templates_and_the_floors_keep_what_makes_the_gate_safe() {
    for name in [WORKFLOW, WORKFLOW_ONLY] {
        let text = source(name);
        assert!(text.contains("\non:\n  pull_request:\n\npermissions: {}\n"), "{name}");
        assert!(text.contains("\n    permissions:\n      contents: read\n    steps:\n"), "{name}");
    }
    for name in [ACTION, WORKFLOW_ONLY] {
        let text = source(name);
        assert!(text.contains(" fetch-depth: 0\n") && text.contains(" persist-credentials: false\n"), "{name}");
    }
    let script = source("tools/audit.sh");
    let floor = |name: &str| {
        let line = script.lines().find_map(|line| line.strip_prefix(name)).expect("the audit has the floor");
        line[1..41].to_owned()
    };
    // The first version does not guard the action.
    assert_ne!(floor("oldest_for_action"), floor("oldest"));
}
