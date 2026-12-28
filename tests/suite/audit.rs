//! The daily audit, `tools/audit.sh`, against a stand-in for `gh`.

use std::path::Path;
use std::process::{Command, Output};

use crate::common::{Repo, code, stderr, stdout};

const TEMPLATE: &str = "consumer/slopgate.yml";

/// A clone of main with a version for each case.
struct Audit {
    repo: Repo,
    script: String,
    too_old: String,
    oldest: String,
    unsupported: String,
}

/// What the API answers for a gated repository. `None` is an error.
#[derive(Clone)]
struct Gate {
    workflow: Option<String>,
    mode: &'static str,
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

fn gate(version: &str) -> Gate {
    Gate { workflow: at(TEMPLATE, version), mode: "100644" }
}

fn audit() -> Audit {
    let repo = Repo::new(&[("a", "too old")]);
    let oldest = repo.commit(&[(TEMPLATE, &source(TEMPLATE))], "oldest");
    repo.commit(&[("a", "later")], "later");
    repo.git(&["checkout", "-q", "-b", "side"]);
    let unsupported = repo.commit(&[("a", "side")], "side");
    repo.git(&["checkout", "-q", "main"]);
    let script = source("tools/audit.sh").lines().fold(String::new(), |script, line| {
        let line = if line.starts_with("oldest=") { format!("oldest={oldest}") } else { line.to_owned() };
        script + &line + "\n"
    });
    Audit { too_old: repo.base_sha.clone(), repo, script, oldest, unsupported }
}

impl Audit {
    fn run(&self, gate: &Gate, repositories: &str) -> Output {
        let workflow = gate.workflow.as_ref().map_or_else(
            || "fail".to_owned(),
            |text| format!("cat '{}'", self.repo.write(".git/workflow", text).display()),
        );
        let (mode, release) = (gate.mode, pinned(TEMPLATE, "actions/checkout"));
        self.repo.script(
            "bin/gh",
            &format!(
                r#"fail() {{ echo "no answer for $path" >&2; exit 1; }}
path=$2
case "$path" in
repos/o/gone) fail ;;
repos/actions/checkout/commits/tags/v*) echo {release} ;;
repos/o/one | repos/o/two | repos/o/partial) echo trunk ;;
*/commits/heads/trunk) echo c0ffee ;;
*/git/trees/c0ffee?recursive=1)
  printf '{{"tree":[{{"path":"x/.github/workflows/slopgate.yml","mode":"100644"}},{{"path":".github/workflows/slopgate.yml","mode":"%s"}}]}}' {mode} | jq -r "$4" ;;
*/contents/.github/workflows/slopgate.yml?ref=c0ffee) {workflow} ;;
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
fn the_audit_accepts_the_template_with_a_supported_version() {
    let audit = audit();
    for version in [&audit.oldest, &audit.repo.git(&["rev-parse", "HEAD"])] {
        let out = audit.run(&gate(version), "one two");
        assert_eq!(code(&out), 0, "{version}: {}", stdout(&out));
        assert_eq!(stdout(&out), "repository 1: intact\nrepository 2: intact\n");
    }
}

#[test]
fn the_audit_refuses_any_other_gate() {
    let audit = audit();
    let good = gate(&audit.oldest);
    let with = |from: &str, to: &str| {
        let text = good.workflow.as_ref().expect("a workflow");
        assert!(text.contains(from), "{from}");
        Gate { workflow: Some(text.replace(from, to)), ..good.clone() }
    };
    let release = pinned(TEMPLATE, "actions/checkout");
    let cases = [
        ("no workflow", Gate { workflow: None, ..good.clone() }),
        ("an empty workflow", Gate { workflow: Some(String::new()), ..good.clone() }),
        ("a link", Gate { mode: "120000", ..good.clone() }),
        ("another step", with("    steps:\n", "    steps:\n      - run: x\n")),
        ("no runner", with(" ubuntu-24.04", "")),
        ("no version of checkout", with(&format!("@{release}"), "")),
        ("a version of checkout that is no release", with(&release, &"b".repeat(40))),
        ("a version of checkout without a comment", with(" # v7", " #7")),
        ("a version before the oldest", gate(&audit.too_old)),
        ("an unsupported version", gate(&audit.unsupported)),
        ("an unknown version", gate(&"e".repeat(40))),
    ];
    for (name, gate) in cases {
        let out = audit.run(&gate, "one");
        assert_eq!(code(&out), 1, "{name}: {}", stdout(&out));
        assert!(stdout(&out).starts_with("::error::repository 1: "), "{name}");
    }
    assert_eq!(code(&audit.run(&good, "")), 1, "an empty list checks nothing");
}

#[test]
fn a_repository_that_cannot_be_read_fails_without_its_name() {
    let audit = audit();
    let out = audit.run(&gate(&audit.oldest), "one gone");
    assert_eq!(code(&out), 1);
    assert!(stdout(&out).contains("repository 1: intact\n::error::repository 2: "), "{}", stdout(&out));
    assert!(!format!("{}{}", stdout(&out), stderr(&out)).contains("gone"));
}
