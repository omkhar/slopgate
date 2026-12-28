//! The daily audit, `tools/audit.sh`, against a stand-in for `gh`.

use std::path::Path;
use std::process::{Command, Output};

use crate::common::{Repo, code, stdout};

const TEMPLATE: &str = "consumer/slopgate.yml";

/// A clone of main with an oldest supported version, a later one, and an unsupported one.
struct Audit {
    repo: Repo,
    script: String,
    versions: [String; 4],
}

fn audit() -> Audit {
    let template = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(TEMPLATE)).expect("a template");
    let repo = Repo::new(&[("a", "too old")]);
    let oldest = repo.commit(&[(TEMPLATE, &template)], "oldest");
    let later = repo.commit(&[("a", "later")], "later");
    repo.git(&["checkout", "-q", "-b", "side"]);
    let side = repo.commit(&[("a", "side")], "side");
    repo.git(&["checkout", "-q", "main"]);
    let script =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/audit.sh")).expect("a script");
    let line = script.lines().find(|line| line.starts_with("oldest=")).expect("the oldest version").to_owned();
    let script = script.replace(&line, &format!("oldest={oldest}"));
    let versions = [repo.base_sha.clone(), oldest, later, side];
    Audit { repo, script, versions }
}

impl Audit {
    /// The template with another version of slopgate.
    fn workflow(&self, version: &str) -> String {
        let template = std::fs::read_to_string(self.repo.root.join(TEMPLATE)).expect("a template");
        let (before, after) = template.split_once("omkhar/slopgate@").expect("the template runs slopgate");
        format!("{before}omkhar/slopgate@{version}{}", &after[40..])
    }

    /// Run the audit when each repository has this gate workflow.
    fn run(&self, workflow: Option<&str>, repositories: &str) -> Output {
        let answer = self.repo.write(".git/answer.yml", workflow.unwrap_or_default());
        let get = if workflow.is_some() { format!("cat '{}'", answer.display()) } else { "exit 1".to_owned() };
        self.repo.script("bin/gh", &format!("case \"$2\" in */commits/HEAD) echo c0ffee ;; *) {get} ;; esac"));
        let script = self.repo.script("audit.sh", "");
        std::fs::write(&script, &self.script).expect("the script is written");
        let path = format!("{}:{}", self.repo.root.join(".git/bin").display(), std::env::var("PATH").expect("a PATH"));
        let mut command = Command::new(script);
        command.arg(env!("CARGO_BIN_EXE_slopgate")).current_dir(&self.repo.root).env("PATH", path);
        command.env("GITHUB_REPOSITORY_OWNER", "o").env("REPOSITORIES", repositories).output().expect("the audit runs")
    }
}

#[test]
fn the_audit_accepts_the_template_with_a_supported_version() {
    let audit = audit();
    for version in &audit.versions[1..3] {
        let out = audit.run(Some(&audit.workflow(version)), "one\ntwo");
        assert_eq!(code(&out), 0, "{version}: {}", stdout(&out));
        assert!(stdout(&out).contains("repository 2: intact"));
    }
}

#[test]
fn the_audit_refuses_any_other_gate() {
    let audit = audit();
    let [too_old, _, later, side] = &audit.versions;
    let good = audit.workflow(later);
    let cases = [
        ("missing", None),
        ("a version before the oldest", Some(audit.workflow(too_old))),
        ("an unsupported version", Some(audit.workflow(side))),
        ("an unknown version", Some(audit.workflow(&"e".repeat(40)))),
        ("another step", Some(format!("{good}        continue-on-error: true\n"))),
        ("empty", Some(String::new())),
    ];
    for (name, workflow) in cases {
        let out = audit.run(workflow.as_deref(), "one");
        assert_eq!(code(&out), 1, "{name}: {}", stdout(&out));
        assert!(stdout(&out).contains("::error::repository 1 of AUDIT_REPOSITORIES"), "{name}");
    }
    assert_eq!(code(&audit.run(Some(&good), "")), 1, "an empty list checks nothing");
}
