//! A throwaway git repository for one test.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use slopgate::{GATED, Measured, Tools, gate, measure};

pub const WINDOW: usize = 6; // the rules are pinned to the number in the README, not to the constant
pub const NO_BASE: &str = "1111111111111111111111111111111111111111";
pub const GATE_WORKFLOW: &str = ".github/workflows/slopgate.yml";

pub const GATE_ACTION: &str = ".github/actions/slopgate/action.yml";

pub type Files<'a> = &'a [(&'a str, &'a str)];

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub struct Repo {
    pub root: PathBuf,
    pub base_sha: String,
}

impl Repo {
    pub fn new(files: Files) -> Self {
        let name = format!("slopgate-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let init = Command::new("git").args(["init", "-q", "-b", "main"]).arg(&root).status().expect("git runs");
        assert!(init.success());
        let mut repo = Self { root, base_sha: String::new() };
        repo.base_sha = repo.commit(files, "base");
        repo
    }

    pub fn git(&self, args: &[&str]) -> String {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"];
        let out = Command::new("git").arg("-C").arg(&self.root).args(identity).args(args).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(path.parent().expect("a file has a folder")).expect("the folder is made");
        std::fs::write(&path, text).expect("the file is written");
        path
    }

    pub fn commit(&self, files: Files, message: &str) -> String {
        for (name, text) in files {
            self.write(name, text);
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    pub fn measure(&self) -> Measured {
        measure(&self.root, &Tools::default()).expect("the checkout is measured")
    }

    /// An untracked program that prints `output` and exits with `code`, to stand in for an analyser.
    pub fn fake_tool(&self, name: &str, output: &str, code: i32) -> PathBuf {
        self.script(name, &format!("cat <<'END'\n{output}\nEND\nexit {code}"))
    }

    /// An untracked shell script, to stand in for an analyser.
    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = self.write(&format!(".git/{name}"), &format!("#!/bin/sh\n{body}\n"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("the tool is executable");
        path
    }

    pub fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_slopgate"));
        command.args(args).current_dir(&self.root);
        for key in ["SLOPGATE_BASE", "SLOPGATE_DEADCODE", "SLOPGATE_VULTURE", "GITHUB_ACTIONS", "GITHUB_EVENT_NAME"] {
            command.env_remove(key);
        }
        command.env("GITHUB_STEP_SUMMARY", self.summary()).envs(env.iter().copied()).output().expect("slopgate runs")
    }

    pub fn ci(&self, base: &str, event: &str) -> Output {
        self.run(&["ci"], &[("SLOPGATE_BASE", base), ("GITHUB_EVENT_NAME", event)])
    }

    pub fn summary(&self) -> PathBuf {
        self.root.join(".git/summary")
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn measured(files: Files) -> Measured {
    Repo::new(files).measure()
}

pub fn keys(measured: &Measured, metric: &str) -> Vec<String> {
    measured.keys(metric).into_iter().map(str::to_owned).collect()
}

pub fn code(out: &Output) -> i32 {
    out.status.code().expect("slopgate exits")
}

pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The metrics that stop `head` from replacing `base`, each judged alone.
pub fn failing(base: &Measured, head: &Measured) -> Vec<&'static str> {
    GATED.into_iter().filter(|metric| !gate::compare(base, head, &BTreeSet::new(), &[*metric]).ok).collect()
}

pub fn block(prefix: &str, count: usize) -> String {
    (0..count).map(|n| format!("{prefix}_{n}(total)\n")).collect()
}

pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
