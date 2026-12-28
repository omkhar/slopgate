use slopgate::manifest::dependencies;

use crate::common::{keys, measured};

const GO_MOD: &str = "module x

go 1.22

require github.com/a/a v1.0.0
require github.com/b/b v1.0.0 // pinned for CVE-2024-1
require github.com/c/c v1.0.0 // indirect

require (
	github.com/d/d v1.0.0
	github.com/e/e v1.0.0 // security fix
	github.com/f/f v1.0.0 // indirect
)

tool (
	golang.org/x/tools/cmd/stringer
	example.com/other/tool
)

retract (
	v1.0.0
	v1.0.1
)

exclude (
	github.com/z/z v1.0.0
)

replace (
	github.com/d/d => ../d
)
replace github.com/e/e => ../e
";
const REQUIREMENTS: &str = "requests==2.0 \\
    --hash=sha256:abc
git+https://github.com/x/y.git#egg=y
https://example.com/foo-1.0.whl
-e .
-r other.txt
--index-url https://example.com
Flask_Cors==1
flask.cors==1
7zip==1
pkg ; python_version<\"3.8\"
extra[security]>=2
named @ https://example.com/named.whl
# comment
    # via requests
";

fn deps(name: &str, text: &str) -> Vec<String> {
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    dependencies(name, &lines).into_iter().collect()
}

#[test]
fn go_mod() {
    assert_eq!(
        deps("go.mod", GO_MOD),
        ["go:github.com/a/a", "go:github.com/b/b", "go:github.com/d/d", "go:github.com/e/e"]
    );
    assert_eq!(deps("go.mod", "require\n"), [] as [&str; 0]);
    assert_eq!(deps("go.mod", "require ( // direct\n\tfoo v1\n)\n"), ["go:foo"]);
    assert_eq!(deps("go.mod", "(\n\tfoo v1\n)\n"), [] as [&str; 0]);
}

#[test]
fn requirements() {
    let expected = ["pip:7zip", "pip:extra", "pip:flask-cors", "pip:named", "pip:pkg", "pip:requests"];
    for name in [
        "requirements.txt",
        "requirements-dev.txt",
        "dev-requirements.txt",
        "requirements/dev.txt",
        "requirements.in",
        "requirements-dev.in",
        "constraints.txt",
        "constraints-3.12.txt",
        "sub/requirements.txt",
    ] {
        assert_eq!(deps(name, REQUIREMENTS), expected, "{name}");
    }
    for name in ["setup.txt", "requirements.md", "requirements/readme.md", "notes/requirements.yml"] {
        assert_eq!(deps(name, REQUIREMENTS), [] as [&str; 0], "{name}");
    }
}

#[test]
fn pyproject() {
    let text = "[project]
dependencies = [\"a>=1\", \"B_b==2\", \"c[extra]>=3\", \"d @ https://example.com/d.whl\"]
[project.optional-dependencies]
docs = [\"e\"]
[dependency-groups]
dev = [\"f\", {include-group = \"docs\"}]
[build-system]
requires = [\"setuptools>=61\"]
[tool.poetry.dependencies]
poetry-only = \"1\"
";
    assert_eq!(
        deps("pyproject.toml", text),
        ["pip:a", "pip:b-b", "pip:c", "pip:d", "pip:e", "pip:f", "pip:setuptools"]
    );
    assert_eq!(deps("pyproject.toml", "[build-system]\nrequires = [\"hatchling\"]\n"), ["pip:hatchling"]);
}

#[test]
fn cargo() {
    let text = "[package]
name = \"x\"
[dependencies]
regex = \"1\"
local = { path = \"../local\" }
[dev-dependencies]
tempfile = \"3\"
[build-dependencies]
cc = \"1\"
[workspace.dependencies]
shared = \"1\"
[target.'cfg(unix)'.dependencies]
libc = \"0.2\"
[features]
extra = []
";
    let expected = ["cargo:cc", "cargo:libc", "cargo:local", "cargo:regex", "cargo:shared", "cargo:tempfile"];
    assert_eq!(deps("Cargo.toml", text), expected);
    assert_eq!(deps("sub/Cargo.toml", text), expected);
}

#[test]
fn package_json() {
    let text = r#"{"dependencies": {"a": "1"}, "devDependencies": {"b": "1"}, "peerDependencies": {"c": "1"},
        "optionalDependencies": {"d": "1"}, "scripts": {"e": "x"}}"#;
    assert_eq!(deps("package.json", text), ["npm:a", "npm:b", "npm:c", "npm:d"]);
}

#[test]
fn workflow_actions() {
    let text = "jobs:
  x:
    steps:
      - uses: \"actions/checkout@abc\"
      - uses: 'actions/cache@abc'
      - uses: actions/setup-go@abc # v5
      - uses: ./local
      - uses: ../other
      - uses: docker://alpine:3
      - uses: docker://ghcr.io/x/y@sha256:abc
      - uses: docker://alpine:3.20@sha256:abc
      - {name: x, uses: evil/flow@abc}
      - \"uses\" : evil/quoted@abc
      - run: echo \"uses: fake/action@x\"
  y:
    uses: org/reusable/.github/workflows/z.yml@v1
";
    let expected = [
        "action:actions/cache",
        "action:actions/checkout",
        "action:actions/setup-go",
        "action:docker://alpine",
        "action:docker://alpine:3.20",
        "action:docker://ghcr.io/x/y",
        "action:evil/flow",
        "action:evil/quoted",
        "action:org/reusable/.github/workflows/z.yml",
    ];
    for name in [".github/workflows/a.yml", "action.yml", ".github/actions/x/action.yaml"] {
        assert_eq!(deps(name, text), expected, "{name}");
    }
    assert_eq!(deps("config.yml", text), [] as [&str; 0]);
}

#[test]
fn a_manifest_that_does_not_parse_declares_nothing() {
    for (name, text) in [
        ("package.json", "{bad"),
        ("package.json", "[]"),
        ("package.json", r#"{"dependencies": null}"#),
        ("package.json", r#"{"dependencies": {"a": 1}, "devDependencies": 7}"#),
        ("pyproject.toml", "[project"),
        ("pyproject.toml", "project = 1"),
        ("Cargo.toml", "[dependencies"),
    ] {
        assert_eq!(deps(name, text), [] as [&str; 0], "{text}");
    }
}

#[test]
fn items_are_keyed_by_manifest_and_tests_declare_none() {
    let head = measured(&[
        ("package.json", "{\"dependencies\": {\"z\\n::error::forged\": \"1\"}}"),
        ("a/requirements.txt", "requests\nrequests\n"),
        ("b/requirements.txt", "requests\n"),
        ("tests/requirements.txt", "left-pad\n"),
        ("testdata/package.json", "{bad"),
        ("tests/fixtures/go.mod", "require x v1\n"),
    ]);
    assert_eq!(
        keys(&head, "dependencies"),
        ["a/requirements.txt: pip:requests", "b/requirements.txt: pip:requests", "package.json: npm:z ::error::forged"]
    );
}

#[test]
fn an_action_is_one_dependency_however_many_workflows_use_it() {
    let workflow = "jobs:\n  a:\n    steps:\n      - uses: actions/checkout@abc\n";
    let other = workflow.replace("actions/checkout", "sigstore/cosign-installer");
    let head = measured(&[
        (".github/workflows/ci.yml", workflow),
        (".github/workflows/release.yml", workflow),
        (".github/workflows/sign.yml", &other),
    ]);
    assert_eq!(keys(&head, "dependencies"), ["action:actions/checkout", "action:sigstore/cosign-installer"]);
}
