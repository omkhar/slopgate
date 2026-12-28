//! Dead-code analysers that know a language. Each one replaces the name matching for its files.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Item, Kind, Tracked};

re!(DEADCODE_LINE, r"^(.+?):(\d+):\d+: unreachable func: (.+)$");
re!(VULTURE_LINE, r"^(.+?):(\d+): unused (?:function|class|method|property) '([^']+)'");

/// Where each analyser is, when it is installed.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    /// `deadcode` from golang.org/x/tools, for Go.
    pub deadcode: Option<PathBuf>,
    /// `vulture`, for Python.
    pub vulture: Option<PathBuf>,
}

impl Tools {
    /// The analysers that `SLOPGATE_DEADCODE` and `SLOPGATE_VULTURE` name.
    #[must_use]
    pub fn from_env() -> Self {
        let named = |key| std::env::var_os(key).filter(|path| !path.is_empty()).map(PathBuf::from);
        Self { deadcode: named("SLOPGATE_DEADCODE"), vulture: named("SLOPGATE_VULTURE") }
    }

    /// The same tools without the ones that failed.
    #[must_use]
    pub fn without(mut self, failed: &[&str]) -> Self {
        if failed.contains(&"deadcode") {
            self.deadcode = None;
        }
        if failed.contains(&"vulture") {
            self.vulture = None;
        }
        self
    }
}

fn code<'a>(files: &'a [Tracked], suffix: &'a str) -> impl Iterator<Item = &'a Tracked> {
    files.iter().filter(move |file| file.kind == Kind::Code && file.suffix == suffix)
}

/// The output of the analyser, or `None` when it could not run or said that it failed.
fn output(command: &mut Command, good: &[i32]) -> Option<String> {
    let out = command.output().ok()?;
    good.contains(&out.status.code()?).then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Functions that no `main` package reaches, in each module that has Go code.
fn deadcode(tool: &Path, root: &Path, files: &[Tracked]) -> Option<Vec<Item>> {
    let sources: BTreeSet<&str> = code(files, ".go").map(|file| file.name.as_str()).collect();
    let modules =
        files.iter().filter(|file| file.kind == Kind::Config && file.name.rsplit('/').next() == Some("go.mod"));
    let mut found = Vec::new();
    for module in modules {
        let dir = module.name.strip_suffix("go.mod").unwrap_or_default();
        if !sources.iter().any(|name| name.starts_with(dir)) {
            continue;
        }
        // Without cgo, loading the packages runs no code from the checkout.
        let mut command = Command::new(tool);
        command.arg("./...").current_dir(root.join(dir)).env("CGO_ENABLED", "0");
        for line in output(&mut command, &[0])?.lines() {
            if let Some(hit) = DEADCODE_LINE.captures(line)
                && let name = format!("{dir}{}", &hit[1])
                && sources.contains(name.as_str())
            {
                found.push(Item::at(&name, hit[2].parse().unwrap_or_default(), &hit[3]));
            }
        }
    }
    Some(found)
}

/// Definitions that no Python file outside the tests uses.
fn vulture(tool: &Path, root: &Path, files: &[Tracked]) -> Option<Vec<Item>> {
    let mut command = Command::new(tool);
    // After "--" a file name that starts with a dash is not read as an option.
    command.arg("--").args(code(files, ".py").map(|file| &file.name)).current_dir(root);
    // vulture exits with 3 when it finds dead code.
    let text = output(&mut command, &[0, 3])?;
    let hits = text.lines().filter_map(|line| VULTURE_LINE.captures(line));
    Some(hits.map(|hit| Item::at(&hit[1], hit[2].parse().unwrap_or_default(), &hit[3])).collect())
}

/// Run each installed analyser whose language is in the checkout: (file suffix, analyser, what it found).
pub(crate) fn run(
    tools: &Tools,
    root: &Path,
    files: &[Tracked],
) -> Vec<(&'static str, &'static str, Option<Vec<Item>>)> {
    type Analyser = fn(&Path, &Path, &[Tracked]) -> Option<Vec<Item>>;
    let all: [(&'static str, &'static str, &Option<PathBuf>, Analyser); 2] =
        [(".go", "deadcode", &tools.deadcode, deadcode), (".py", "vulture", &tools.vulture, vulture)];
    let mut results = Vec::new();
    for (suffix, name, tool, analyse) in all {
        if let Some(tool) = tool
            && code(files, suffix).next().is_some()
        {
            results.push((suffix, name, analyse(tool, root, files)));
        }
    }
    results
}
