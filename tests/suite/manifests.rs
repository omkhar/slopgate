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

#[test]
fn a_module_that_go_reads_in_another_way_counts() {
    let go = |text: &str| keys(&measured(&[("go.mod", text)]), "dependencies").join(" ").replace("go.mod: ", "");
    // Go needs no blank around a bracket or before a comment, and a bracket or `//` in a string is text.
    assert_eq!(go("require(\n\tfoo v1\n)\nrequire bar v1// x\nrequire(// x\n\tbaz v1\n)\n"), "go:bar go:baz go:foo");
    assert_eq!(go("exclude(\n\tfoo v1\n)\nrequire\t\"bar\" v1\n"), "go:\"bar\"");
    for target in ["\"./x ( // y\"", "`./x ( // y`", "\"./x\\\" ( // y\"", "./x(y", "./x/ // ("] {
        assert_eq!(go(&format!("replace a => {target}\nrequire foo v1\n")), "go:foo", "{target}");
    }
}

#[test]
fn an_indirect_module_that_the_code_imports_counts() {
    let module =
        "module x\n\nrequire (\n\tb.io/a v1.0.0 // indirect\n\tb.io/a/sub v1.0.0\n\tc.io/d v1.0.0 // indirect\n)\n";
    let found = |files: &[(&str, &str)]| keys(&measured(files), "dependencies");
    let direct = "go.mod: go:b.io/a/sub";
    let of = |code: &str| found(&[("go.mod", module), ("cmd/a.go", code)]);
    assert_eq!(of("package a\n\nimport (\n\t\"fmt\"\n\tx \"b.io/a/other\" // x\n)\n"), ["go.mod: go:b.io/a", direct]);
    assert_eq!(of("package a\n\nimport \"c.io/d\"\n"), [direct, "go.mod: go:c.io/d"]);
    // The longest module holds the package. A text in the code, and a name that only begins like a module, are no import.
    assert_eq!(
        of("package a\n\nimport \"b.io/a/sub/x\"\n\nimport \"b.io/ab\"\n\nvar a = `\n\"c.io/d\"\n`\n"),
        [direct]
    );
    // The nearest go.mod decides.
    let nested = [("go.mod", module), ("sub/go.mod", "module y\n"), ("sub/a.go", "package a\n\nimport \"c.io/d\"\n")];
    assert_eq!(found(&nested), [direct]);
}

#[test]
fn a_requirement_that_names_an_address_counts() {
    let found = |line: &str| {
        keys(&measured(&[("requirements.txt", line)]), "dependencies").join(" ").replace("requirements.txt: ", "")
    };
    let git = "pip:git+https://b.io/a/tool";
    for line in [
        "git+https://b.io/a/tool@v1\n",
        "-e git+https://b.io/a/tool#egg=x\n",
        "--editable=git+https://b.io/a/tool ; x\n",
    ] {
        assert_eq!(found(line), git, "{line}");
    }
    assert_eq!(found("git+ssh://git@b.io/a/tool.git@feature/x\n"), "pip:git+ssh://git@b.io/a/tool.git");
    assert_eq!(found("https://b.io/tool-1.0.whl\n"), "pip:https://b.io/tool-1.0.whl");
    assert_eq!(found("tool[x] @ https://b.io/tool.whl\n"), "pip:https://b.io/tool.whl pip:tool");
    for line in ["# https://b.io/a\n", "--index-url https://b.io/simple\n", "-r other.txt\n", "./tool.whl\n"] {
        assert_eq!(found(line), "", "{line}");
    }
}

#[test]
fn only_a_go_mod_is_the_module_of_a_go_file() {
    let go = "package a\n\nimport \"example.com/b/c\"\n\nfunc F() { c.G() }\n";
    let module = "module example.com/a\n\nrequire example.com/b v1.0.0 // indirect\n";
    let found = measured(&[("go.mod", module), ("in/a.go", go), ("z.json", "{}\n"), ("z.toml", "a = 1\n")]);
    assert_eq!(found.more["dependencies"].len(), 1);
}
