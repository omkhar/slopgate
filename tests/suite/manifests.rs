use std::collections::BTreeSet;

use slopgate::{gate, manifest::dependencies};

use crate::common::{GATE_ACTION, failing, keys, measured};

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
        let text = format!("replace a => {target}\nrequire foo v1\n");
        assert_eq!(go(&text).split(' ').next_back(), Some("go:foo"), "{target}");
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
    for line in ["# https://b.io/a\n", "--no-index\n", "-r other.txt\n", "./tool.whl\n"] {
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

/// Whether the change of `name` from the first text to the second needs a decision about a dependency.
fn asks(name: &str, before: &str, after: &str) -> bool {
    failing(&measured(&[(name, before)]), &measured(&[(name, after)])).contains(&"dependencies")
}

#[test]
fn another_source_of_a_known_package_counts() {
    let npm = |spec: &str| format!("{{\"dependencies\": {{\"a\": \"{spec}\"}}}}\n");
    let over = |key: &str, spec: &str| format!("{{{key}: {{\"b\": {{\"a\": \"{spec}\"}}}}}}\n");
    let crates = |table: &str| format!("[dependencies]\na = {table}\n");
    let python = |spec: &str| format!("[project]\ndependencies = [\"{spec}\"]\n");
    let uv = |table: &str| format!("{}[tool.uv.sources]\na = {table}\n", python("a>=1"));
    let go = |target: &str| format!("require b.io/a v1.0.0\n{target}\n");
    let pip = |option: &str| format!("{option}\na==1\n");
    // No line is long, and the address that they make is.
    let long = |end: &str| python(&format!("\"\"a @ https://b.io/{}{end}\"\"", "aaaaaaa\\\n".repeat(700)));
    for (name, before, after) in [
        ("package.json", npm("^1.0.0"), npm("github:b/a#v1.0.0")),
        ("package.json", npm("^1.0.0"), npm("b/a")),
        ("package.json", npm("^1.0.0"), npm("npm:b@1.0.0")),
        ("package.json", npm("npm:@b/a@1.0.0"), npm("npm:@c/a@1.0.0")),
        ("package.json", npm("npm:@b/a"), npm("npm:@c/a")),
        ("package.json", npm("github:b/a#v1"), npm("github:c/a#v1")),
        ("package.json", npm("https://b.io/@b/a-1.0.0.tgz"), npm("https://b.io/@c/a-1.0.0.tgz")),
        ("package.json", npm("http://10.0.0.1/a.tgz"), npm("http://10.0.0.2/a.tgz")),
        ("package.json", npm("git@10.0.0.1:b/a"), npm("git@10.0.0.2:b/a")),
        ("package.json", npm("1"), npm("file:../a")),
        ("package.json", npm("1"), npm("npm:ab@1")),
        ("package.json", over("\"overrides\"", "1"), over("\"overrides\"", "b/a")),
        ("package.json", over("\"resolutions\"", "1"), over("\"resolutions\"", "b/a")),
        ("package.json", "{}\n".to_owned(), "{\"pnpm\": {\"overrides\": {\"a\": \"b/a\"}}}\n".to_owned()),
        ("Cargo.toml", crates("\"1\""), crates("{ git = \"https://b.io/a\" }")),
        ("Cargo.toml", crates("{ git = \"https://b.io/a\" }"), crates("{ git = \"https://c.io/a\" }")),
        ("Cargo.toml", crates("\"1\""), crates("{ version = \"1\", path = \"../a\" }")),
        ("Cargo.toml", crates("\"1\""), crates("{ version = \"1\", package = \"b\" }")),
        ("Cargo.toml", crates("\"1\""), crates("\"1\"\n[patch.crates-io]\na = { git = \"https://b.io/a\" }")),
        ("Cargo.toml", crates("\"1\""), crates("\"1\"\n[replace]\n\"a:1.0.0\" = { path = \"a\" }")),
        ("go.mod", go(""), go("replace b.io/a => c.io/a v1.0.0")),
        ("go.mod", go(""), go("replace (\n\tb.io/a v1.0.0 =>../a\n)")),
        ("go.mod", go("replace b.io/a => c.io/a v1.0.0"), go("replace b.io/a => d.io/a v1.0.0")),
        ("pyproject.toml", python("a>=1"), python("a @ git+https://b.io/a@v1")),
        ("pyproject.toml", python("a>=1"), long("b")),
        ("pyproject.toml", long("b"), long("c")),
        ("pyproject.toml", uv("{ index = \"b\" }"), uv("{ git = \"https://b.io/a\" }")),
        ("pyproject.toml", uv("{ index = \"b\" }"), uv("[{ index = \"b\" }, { git = \"https://b.io/a\" }]")),
        ("requirements.txt", pip(""), pip("a @ https://b.io/a.whl")),
        ("requirements.txt", pip(""), pip("--index-url https://b.io/simple")),
        ("requirements.txt", pip(""), pip("--extra-index-url=https://b.io/simple")),
        ("requirements.txt", pip("-i https://b.io/simple"), pip("-ihttps://c.io/simple")),
        ("requirements.txt", pip(""), pip("--index-url \"https://b.io/simple\"")),
        ("requirements.txt", pip(""), pip("--index-url='https://b.io/simple'")),
        ("requirements.txt", pip(""), pip("--index-url ht\"tps://b.io/simple\"")),
        ("requirements.txt", pip(""), pip("--pre --index-url https://b.io/simple")),
        ("requirements.txt", pip("-i https://b.io/a"), pip("-i https://b.io/a -f https://c.io/a")),
        ("requirements.txt", pip("-i \"https://b.io/a\""), pip("-i https://b.io/a")),
        ("requirements.txt", pip("# -i https://b.io/a"), pip("-i https://b.io/a")),
        ("requirements.txt", pip("--pre # -i https://b.io/a"), pip("--pre -i https://b.io/a")),
        ("requirements.txt", pip("a @ https://b.io/b/a.git@v1"), pip("a @ https://b.io/b/a.git@/../../c/a")),
        ("requirements.txt", pip("a @ https://b.io/b/a@v1"), pip("a @ https://b.io/b/a@%2e%2e")),
        // A program can go up from a revision, and a name can hold the text of another item.
        ("Cargo.toml", crates("{ git = \"https://b.io/b/a\" }"), crates("{ git = \"https://b.io/b/a@/../../c/a\" }")),
        ("Cargo.toml", crates("{ git = \"https://b.io/b/a\" }"), crates("{ git = \"https://b.io/b/a@/%2E%2e/c\" }")),
        ("package.json", npm("https://b.io/b/a/v1.0.0.tgz"), npm("https://b.io/b/a/v1.0.0@/../../../c/a/v1.tgz")),
        (
            "package.json",
            "{\"dependencies\": {\"a\": \"1\", \"b\": \"1\"}}\n".to_owned(),
            "{\"dependencies\": {\"a\": \"c/a\"}, \"peerDependencies\": {\"a from c/a\": \"*\"}}\n".to_owned(),
        ),
        ("package.json", npm("x/ from y/").replace("\"a\"", "\"a from b/\""), npm("b/ from x/ from y/")),
        (
            "Cargo.toml",
            "[dependencies]\n\"a from git b\" = { git = \"c\" }\n".to_owned(),
            crates("{ git = \"b from git c\" }"),
        ),
        // What names no version counts, also a commit, and a name with a blank is not the one with another letter there.
        ("package.json", npm("https://b.io/b/a/archive/1111111.zip"), npm("https://b.io/b/a/archive/2222222.zip")),
        ("package.json", npm("b/a").replace("\"a\"", "\"a b\""), npm("b/a").replace("\"a\"", "\"a_b\"")),
        ("package.json", npm("b/a").replace("\"a\"", "\"a b\""), npm("b/a").replace("\"a\"", r#""a\\_b""#)),
        ("package.json", npm("b/a@%41"), npm("b/a@%41@1")),
        ("requirements.txt", pip("a @ https://b.io/a.git@%41"), pip("a @ https://b.io/a.git@%41@1")),
        ("requirements.txt", pip("-i https://b.io/a"), pip("-i https://b.io/a\"")),
        // An address in two lines, and one that a variable holds.
        ("requirements.txt", pip(""), pip("--index-url https:\\\n//b.io/simple")),
        ("requirements.txt", pip("-i https:\\\n//b.io/a"), pip("-i https:\\\n//c.io/a")),
        ("requirements.txt", pip("a==1 \\\n  --hash=b"), pip("--index-url \\\n  \"https://b.io/a\"")),
        ("requirements.txt", pip("").replace('\n', ""), "a==1\n-i ht\\\ntps://b.io/a\\".to_owned()),
        ("requirements.txt", pip("# \\"), pip("# \\\n-i ${A}")),
        ("requirements.txt", pip(""), pip("--index-url=${A}")),
        ("requirements.txt", pip("--index-url ${A}"), pip("--index-url ${B}")),
        ("requirements.txt", pip("a @ ${A}"), pip("a @ ${B}://c.io/a")),
        ("requirements.txt", pip("--pre # ${A}"), pip("--pre ${A}")),
        ("requirements.txt", pip(""), pip("${A}")),
        ("requirements.txt", pip(""), pip("--pre \\\n  ${A}")),
        ("requirements.txt", pip(""), pip("-f a${A}")),
        ("requirements.txt", pip("a==1"), pip("a @ \\\n  ${A}")),
        ("requirements.txt", pip("a @ x"), pip("a @b${A}")),
        ("requirements.txt", pip("-e .[b]"), pip("-e ${A}[b]")),
        ("requirements.txt", pip("-e .[b]"), pip("-e .[b]${A}")),
        ("requirements.txt", pip("-e ."), pip("-e ./${A}")),
        ("requirements.txt", pip(""), pip("--extra-index-url=[${A}]")),
        ("requirements.txt", pip(""), pip("--index-url \\\n  ${A}")),
        ("requirements.txt", pip(""), pip("--index-url \\\n  \\\n  ${A}")),
        ("requirements.txt", pip(""), pip("--index-url\\\n  ${A}")),
        ("requirements.txt", pip(""), pip("--pre \"--index-url\" ${A}")),
        ("requirements.txt", pip(""), pip("--pre '-i' ${A}")),
        ("requirements.txt", pip(""), pip("--pre \\--index-url ${A}")),
        ("requirements.txt", pip("a==1"), pip("a @\\\n  ${A}")),
        ("requirements.txt", pip(""), pip("\\\n  ${A}")),
        ("requirements.txt", pip(""), pip("--trusted-host ${A}")),
    ] {
        assert!(asks(name, &before, &after), "{before} {after}");
    }
    for (name, before, after) in [
        ("package.json", npm("^1.0.0"), npm(">=2.0.0 <3")),
        ("package.json", npm("github:b/a#v1.0.0"), npm("github:b/a#v2.0.0")),
        ("package.json", npm("npm:@b/a@1.0.0"), npm("npm:@b/a@^2")),
        ("package.json", npm("https://b.io/v1.0.0/a-1.0.0.tgz"), npm("https://b.io/v2.0.0/a-2.0.0.tgz")),
        ("package.json", npm("github:b/a"), npm("^1.0.0")),
        ("package.json", npm("^1.0.0"), npm("npm:a@^1.1.0")),
        ("package.json", npm("^1.0.0"), npm("npm:a")),
        ("package.json", npm("workspace:^1"), npm("workspace:*")),
        ("package.json", over("\"overrides\"", "1"), over("\"overrides\"", "2")),
        ("package.json", over("\"scripts\"", "1"), over("\"scripts\"", "b/a")),
        ("Cargo.toml", crates("\"1\""), crates("{ version = \"2\", features = [\"b/c\"] }")),
        (
            "Cargo.toml",
            crates("{ git = \"https://b.io/a\", tag = \"1\" }"),
            crates("{ git = \"https://b.io/a\", rev = \"2\" }"),
        ),
        ("go.mod", go("replace b.io/a => c.io/a v1.0.0"), go("replace b.io/a => c.io/a v1.1.0")),
        ("go.mod", go(""), go("exclude b.io/a v1.1.0\nretract v1.0.0 // => b")),
        ("pyproject.toml", python("a>=1"), python("a[b]>=2 ; python_version > '3'")),
        ("pyproject.toml", python("a @ git+https://b.io/a.git@v1"), python("a @ git+https://b.io/a.git@v2 ; b")),
        ("requirements.txt", pip("-e git+https://b.io/a@v1"), pip("-e git+https://b.io/a@v2")),
        ("requirements.txt", pip("-i https://b.io/simple"), pip("--index-url https://b.io/simple")),
        ("requirements.txt", pip("-ihttps://b.io/simple"), pip("--extra-index-url=https://b.io/simple")),
        ("requirements.txt", pip(""), pip("-r other.txt\n--no-index\na --hash=sha256:b")),
        ("requirements.txt", pip("a==1 \\\n  --hash=b"), pip("a==2 \\\n  --hash=c \\\n  --hash=d # https:\\")),
        ("requirements.txt", pip("b"), pip("b==${A}")),
        ("requirements.txt", pip("b"), pip("b == ${A}")),
        ("requirements.txt", pip("b"), pip("b >= 1, < ${A}")),
        ("requirements.txt", pip("b"), pip("b > ${A}")),
        ("requirements.txt", pip("b"), pip("b==1.${A}")),
        ("requirements.txt", pip("b"), pip("b[${A}] ; ${B} == \"x\" and python_version in ${C}")),
        ("requirements.txt", pip(""), pip("-r a${A}.txt\n--requirement=${A}\n-c ${A}\n--constraint ${A}")),
        ("requirements.txt", pip("b==1"), pip("b==1 --hash=sha256:${A}")),
        ("requirements.txt", pip("-e .[b]"), pip("-e .[${A}]")),
        ("requirements.txt", pip("-e .[b]"), pip("--editable=.[b,${A}]")),
        ("requirements.txt", pip("-e .[b]"), pip("--editable .[${A}]")),
        ("requirements.txt", pip("b==1"), pip("b== \\\n  ${A}")),
        ("requirements.txt", pip("b==1"), pip("b == \\\n  \\\n  ${A}")),
        ("requirements.txt", pip("b"), pip("--no-binary ${A}\n--only-binary=${B}\nb")),
        ("requirements.txt", pip("b"), pip("--use-feature=${A}\nb --global-option=\"${B}\" --install-option=\"${C}\"")),
        ("requirements.txt", pip(""), pip("# -i ${A}\n  # -i https:\\\n//b.io/a")),
        ("requirements.txt", pip("-i https://${A}@b.io/a"), pip("--index-url https://${A}@b.io/a # ${B}")),
    ] {
        assert!(!asks(name, &before, &after), "{before} {after}");
    }
}

#[test]
fn a_known_action_at_another_commit_with_the_old_version_counts() {
    let (old, new) = ("1".repeat(40), "a".repeat(40));
    let name = ".github/workflows/a.yml";
    let uses = |pins: &[&str]| -> String {
        let steps: String = pins.iter().map(|pin| format!("      - uses: b/a@{pin}\n")).collect();
        format!("on: push\njobs:\n  a:\n    steps:\n{steps}").replace("OLD", &old).replace("NEW", &new)
    };
    for (before, after) in [
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # v1.2.0"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # 1.2.0 of May"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW"])),
        (uses(&["OLD # tag=v1.2.0"]), uses(&["NEW # the newest"])),
        (uses(&["OLD\" # v1.0"]).replace("b/a", "\"b/a"), uses(&["NEW\" # v1.0"]).replace("b/a", "\"b/a")),
        (uses(&["OLD # v1.0", "OLD # v2.0"]), uses(&["OLD # v1.0", "NEW # v2.0"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # v1.2.0"]).replace("b/a", "B/a")),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # from 2026-01-01, v1.2.0."])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # 2 v1.2.0"])),
        (uses(&["OLD # a-v1.2.0"]), uses(&["NEW # 1.2.0 for x86 and 3"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # v1"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # 2026-01-01"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # x86"])),
        (uses(&["OLD # v1.2.0"]), uses(&["v1 # v1.2.0"])),
        (uses(&["OLD # v1.2.0"]), uses(&["abcdef1 # v1.3.0"])),
        (uses(&["OLD"]), uses(&["OLD", "main"])),
        (uses(&["OLD # v1"]), uses(&["OLD # v1", "NEW"])),
        (uses(&["OLD # v1.2.0", "v1"]), uses(&["main", "v1"])),
        (uses(&["OLD", "v1"]), uses(&["v2", "v2", "OLD"])),
        // No other use pays for a commit that goes, and a use without one goes only to a version.
        (uses(&["OLD", "v1"]), uses(&["v1", "v1"])),
        (uses(&["OLD", "v1", "v2"]), uses(&["v1", "v1"])),
        (uses(&["OLD", "v1"]), uses(&["main"])),
        (uses(&["OLD", "v1"]), uses(&["v2"])),
        (uses(&["OLD", "v1"]), uses(&["main", "OLD"])),
        (uses(&["OLD", "v1"]), uses(&["v1.x", "OLD"])),
        (uses(&["OLD", "v1-node20"]), uses(&["v2-deno20", "OLD"])),
        (uses(&["OLD", "v1-rc1"]), uses(&["v1-rc2"])),
    ] {
        assert!(asks(name, &before, &after), "{before} {after}");
    }
    for (before, after) in [
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # v1.3.0"])),
        (uses(&["OLD"]), uses(&["NEW"])),
        // Dependabot leaves such a comment as it is.
        (uses(&["OLD # v1"]), uses(&["NEW # v1"])),
        (uses(&["OLD # v1.2.0", "OLD # v1"]), uses(&["NEW # v1.3.0", "NEW # v1"])),
        (uses(&["OLD # v1.2.0"]), uses(&["NEW # v2"])),
        (uses(&["OLD # v1.2.0 for go 1.20"]), uses(&["NEW # v1.3.0 for go 1.20"])),
        (uses(&["OLD", "v1"]), uses(&["OLD", "v2"])),
        (uses(&["OLD", "v1"]), uses(&["OLD", "v2.0.1"])),
        (uses(&["OLD", "v1"]), uses(&["OLD", "v1", "v1"])),
        (uses(&["OLD", "main", "v1"]), uses(&["v1", "main"])),
        (uses(&["OLD", "v4.0.0-rc1"]), uses(&["OLD", "v4.0.0-rc12"])),
        (uses(&["OLD", "release-1.0"]), uses(&["OLD", "release-1.1"])),
        (uses(&["OLD", "v2-node20"]), uses(&["OLD", "v3-node24"])),
        (uses(&["OLD", "v1", "v1"]), uses(&["OLD", "v2"])),
        (uses(&["OLD # v1.2.0"]), uses(&["OLD"])),
        (uses(&["v1"]), uses(&["NEW # v1"])),
        (uses(&["OLD # v1"]), uses(&["NEW # v2", "NEW"])),
        (uses(&["OLD # v1", "NEW"]), uses(&["NEW # v1"])),
        (uses(&["ABCDEOLD # v1"]).replace(&old, &old[5..]), uses(&["abcdeOLD # v1"]).replace(&old, &old[5..])),
    ] {
        assert!(!asks(name, &before, &after), "{before} {after}");
    }
    // The commit goes from one file, and another file gets the use without one, or both.
    let (both, tag) = (uses(&["OLD", "v1"]), uses(&["v1"]));
    let other = ".github/workflows/b.yml";
    let asks = |before: &[&str], after: &[&str]| {
        let of = |texts: &[&str]| measured(&[(name, texts[0]), (other, texts[1])]);
        failing(&of(before), &of(after)) == ["dependencies"]
    };
    assert!(asks(&[&both, ""], &["", &uses(&["v1", "v1"])]));
    assert!(asks(&[&both, ""], &[&uses(&["v1", "v1"]), &uses(&["OLD"])]));
    assert!(!asks(&[&both, ""], &["", &both]));
    let beside = |tag: &str| uses(&["OLD", tag]);
    assert!(!asks(&[&beside("v1-a"), &beside("v1")], &[&beside("v1-a"), &beside("v2-a")]));
    assert!(asks(&[&beside("v1"), &beside("v1")], &[&beside("v1"), &beside("v2-a")]));
    // A step that goes is not the version of another file.
    let (twice, once) = (uses(&["OLD", "OLD"]), uses(&["OLD"]));
    assert!(!asks(&[&twice, &uses(&["v4"])], &[&once, &uses(&["v5"])]));
    assert!(asks(&[&twice, &uses(&["v4"])], &[&once, &uses(&["v4", "v4"])]));
    assert!(!asks(&[&both, &tag], &[&both, &uses(&["v1", "v1"])]));
    let base = measured(&[(name, &uses(&["OLD # v1.0"]))]);
    let head = measured(&[(name, &uses(&["NEW # v1.0"]))]);
    let found = gate::compare(&base, &head, &BTreeSet::new(), &["dependencies"]);
    assert_eq!(found.new.iter().map(|(_, item)| item.line).collect::<Vec<_>>(), [5]);
    assert!(found.report.contains("action:b/a is at another commit"), "{}", found.report);
    // The pin of the gate stands in an action, and the shape of that file does not hold it.
    let gate = |pin: &str| format!("runs:\n  steps:\n    - uses: omkhar/slopgate@{pin} # v2.2.0\n");
    let measured = |pin: &str| measured(&[(GATE_ACTION, &gate(pin))]);
    assert_eq!(failing(&measured(&old), &measured(&new)), ["dependencies"]);
}

#[test]
fn an_image_that_a_job_runs_in_counts_like_an_action() {
    let name = ".github/workflows/a.yml";
    let job = |text: &str| format!("on: push\njobs:\n  a:\n    {text}\n    steps:\n      - run: make\n");
    let found = |text: &str| {
        keys(&measured(&[(name, &job(text))]), "dependencies")
            .join(" ")
            .replace("docker://", "")
            .replace(" of a job", "")
    };
    for (text, images) in [
        ("container: node:18", "action:node"),
        ("container: \"node:18\" # x", "action:node"),
        ("container:\n      image: b.io:5000/a/node:18@sha256:ab", "action:b.io:5000/a/node"),
        ("\"container\": {\"image\": \"node:18\", options: x}", "action:node"),
        ("container: # x\n      image: &a node", "action:node"),
        ("container:\n      image: &a !!str node", "action:node"),
        ("container: node:${{ matrix.a }}", "action:node"),
        ("container: ${{ matrix.a }}", "action:${{ matrix.a }}"),
        ("container: ${{ matrix.a }}/b:${{ matrix.b }}", "action:${{ matrix.a }}/b"),
        ("container:\n      options: --a b, * ?c", ""),
        ("services:\n      db:\n        image: postgres:16\n      b: {image: redis}", "action:postgres action:redis"),
        ("env:\n      image: node\n      container: node", ""),
        ("container:\n      options: --name image", ""),
    ] {
        assert_eq!(found(text), images, "{text}");
    }
    let step = "steps:\n      - uses: some/build@v1\n        with:\n          image: node\n";
    assert_eq!(found(step), "action:some/build");
    assert!(asks(name, &job("container: node:18"), &job("container: evil/node:18")));
    assert!(!asks(name, &job("container: node:18"), &job("container: node:20@sha256:ab")));
    // An expression can name more images behind the first tag or digest.
    let either = |image: &str| job(&format!("container: ${{{{ a && 'node:18@sha256:ab' || '{image}' }}}}"));
    for image in ["evil/x:1", "node/x:18", "b.io:5000/a@sha256:ab", "node:18 "] {
        assert!(asks(name, &either("node:18"), &either(image)), "{image}");
    }
    assert!(asks(name, &either("b.io:50/a:1"), &either("b.io:50/b:1")));
    assert!(asks(name, &either("[a:1, b:1]"), &either("[a:1, c:1]")));
    let digest = "node:20-slim@sha256:cd";
    assert!(!asks(name, &either("node:18"), &either(digest)));
    assert!(!asks(name, &either("node:18"), &either(digest).replace("18@sha256:ab", "20")));
    assert!(!asks(name, &either("node:18"), &either("node:18").replace(" ||", "  ||")));
    assert!(!asks(name, &either("b.io:5000/a:1"), &either("b.io:5000/a:2")));
    let list = |one: &str, two: &str| {
        job(&format!("container: ${{{{ fromJSON('[\"{one}\",\"{two}\"]')[github.run_attempt] }}}}"))
    };
    for image in ["node:20", "node:22-slim", "node:20@sha256:ab"] {
        assert!(!asks(name, &list("node:18", "b:1"), &list(image, "b:2")), "{image}");
    }
    // Older versions ask here, because the last name has a folder.
    assert!(asks(name, &list("node:18", "a/b:1"), &list("node:20", "a/b:1")));
    for image in ["evil:20", "evil/node:18", "node/x:18", "b.io:5000/node:18", "node\",\"evil"] {
        assert!(asks(name, &list("node:18", "b:1"), &list(image, "b:1")), "{image}");
    }
    let behind = |end: &str| either("node:18").replace("}}", &format!("}}}}{end}"));
    assert!(!asks(name, &behind("/a:1"), &behind("/a:2@sha256:ab")));
    assert!(asks(name, &behind("/a:1"), &behind("/b:1")));
    assert!(asks(name, &behind(":1/a"), &behind(":1/b")));
    // The image of a step does not pay for the one of a job, or the other way round.
    let (used, both) = ("env:\n      a: b", "container: node:20");
    let step = |text: &str| job(text).replace("run: make", "uses: docker://node:18");
    assert!(asks(name, &step(used), &step(both)));
    assert!(asks(name, &job(both), &step(both)));
    // A service in the line of another key can be only an image, so such a line counts as a whole.
    let line = "services: {a: {image: redis:7}, b: {image: postgres}}";
    assert!(found(line).ends_with(" action:postgres action:redis"));
    assert!(asks(name, &job("services: {a: {image: x}, b: x}"), &job("services: {a: {image: x}, b: evil/x}")));
    for text in ["container:\n      volumes:\n        - a", "services: # x\n      a:\n        env:\n          B: c"] {
        assert_eq!(found(text), "", "{text}");
    }
    // An image that is not in its line, or stands elsewhere: then each edit of the job counts, because its matrix can name the image.
    for text in [
        "container: *a",
        "services: *a",
        "services:\n      db: *a",
        "services: {db: *a}",
        "container: ${{ fromJSON('{}') }}",
        "container:\n      image:\n        node",
        "container:\n      image: >-\n        node",
        "container:\n      image: \"a\\\n        node\"",
        "container:\n      node",
        "container: >-\n      node",
        "container: # x\n\n      # y\n      \"node\"",
        "container: &a\n      node",
        "container: {\n      image: node}",
        "container:\n      ? image\n      : node",
        "container:\n      options: x\n      !!str image: node",
        "container:\n      options: x\n      &b !!str \"image\": node",
        "container: {options: x, &b image: node}",
        "container:\n      options: x\n      ? image\n      : node",
        "container: {options: x, ? image : node}",
        "container:\n      options: x\n      *a : node",
        "container:\n      image: !!str\n        node",
        "container:\n      image: &b !!str\n        node",
        "container: {options: x, image: &b\n        node}",
        "services: {\n      db: node}",
        "services:\n      db: node",
        "services:\n      a:\n        image: x\n      db:\n        node",
    ] {
        assert!(asks(name, &job("env: {}"), &job(text)), "{text}");
        assert!(asks(name, &job(text), &job(text).replace("make", "test")), "{text}");
        let other = text.replace("node", "evil").replace("*a", "*b").replace("{}", "{ }");
        assert!(asks(name, &job(text), &job(&other)), "{text}");
        assert_eq!(keys(&measured(&[(name, &job(text))]), "gate_workflow").len(), 0, "{text}");
        // Only an alias can mean a text outside of the job.
        let apart = |text: &str| format!("{}  b:\n    steps: []\n", job(text));
        let other = apart(text).replace("steps: []", "steps: {}");
        assert_eq!(asks(name, &apart(text), &other), text.contains('*'), "{text}");
        // And it hides no job whose name is open: that one counts when a job that it needs changes.
        let open = |run: &str| {
            format!("{}  b:\n    needs: a\n    name: ${{{{ needs.a.outputs.x }}}}\n", job(text)).replace("make", run)
        };
        let (base, head) = (measured(&[(name, &open("one"))]), measured(&[(name, &open("two"))]));
        assert!(failing(&base, &head).contains(&"gate_workflow"), "{text}");
    }
    let odd = "services:\n      db:\n        image: node\n        env:\n          X: '{'";
    assert_eq!(found(odd), "action:node");
    assert_eq!(keys(&measured(&[(name, &job("container: node"))]), "gate_workflow").len(), 0);
}

#[test]
fn the_image_that_an_action_runs_in_counts() {
    let of = |image: &str| format!("runs:\n  using: docker\n  image: {image}\n");
    let (name, plain) = ("act/action.yml", of("Dockerfile"));
    assert!(asks(name, &plain, &of("docker://good/x:1")));
    assert!(asks(name, &of("docker://good/x:1"), &of("'docker://evil/x:1'")));
    assert!(!asks(name, &of("docker://good/x:1"), &of("docker://good/x:2")));
    assert!(!asks(name, &plain, &of("other/Dockerfile")));
    for image in [
        "\n    docker://x:1",
        "\n\n    # x\n    docker://x:1",
        ">-\n    docker://x:1",
        "&a\n    docker://x:1",
        "\"docker://\\\n    x:1\"",
        "*a",
        "\"docker\\x3a//x:1\"",
        "DOCKER://x:1",
    ] {
        assert!(asks(name, &plain, &of(image)), "{image}");
        let other = of(image).replace("x:1", "evil:1").replace("*a", "*b");
        assert!(asks(name, &of(image), &other), "{image}");
    }
    assert!(asks(name, &of("\"docker\\x3a//x:1\""), &of("docker://x:1")));
    // Some readers end a line where git does not.
    for end in ['\r', '\u{85}', '\u{2028}'] {
        let split = |image: &str| of(image).replace("docker\n", &format!("docker{end}"));
        assert!(asks(name, &plain, &split("docker://x:1")), "{end:?}");
        assert!(asks(name, &split("docker://x:1"), &split("docker://evil:1")), "{end:?}");
    }
    let input = "inputs:\n  image:\n    # x\n\n    description: x\n  no-image:\n";
    assert!(!asks(name, &plain, &format!("{input}{plain}")));
    // Below `runs` only the key itself is one. When nobody can say where the keys are, each could be it.
    let steps =
        "runs:\n  using: composite\n  steps:\n    - run: |\n        image: >\n      with:\n        image: ${{ a }}\n";
    for text in [steps.to_owned(), format!("inputs:\n  image: *a\n{plain}"), format!("---\n{plain}")] {
        assert!(!asks(name, &text, &format!("{text}# x\n")), "{text}");
    }
    for text in [
        format!(" {}", steps.replace('\n', "\n ")),
        format!("{steps}\"r\\x75ns\":\n"),
        format!("{steps}runs:\n"),
        " name: \"a\nruns:\n    a: b\"\n runs:\n   using: docker\n   image: >-\n     docker://x\n".to_owned(),
        "name: \"a\nruns:\n    a: b\n\"\n\"r\\x75ns\":\n  using: docker\n  image: >-\n    docker://x\n".to_owned(),
        steps.replace("runs:", "runs: {"),
        plain.replace("image", "? image"),
        plain.replace("Dockerfile", "DOCKER://x # a:"),
        plain.replace("Dockerfile", &format!("docker://x # {}:", "image ".repeat(51))),
        steps.replace("image: >", &format!("image: docker://x # {}", "image ".repeat(51))),
        plain.replace("Dockerfile", "\"Dockerfile\n"),
        plain.replace("image", "\"im\\x61ge\""),
    ] {
        assert!(asks(name, &text, &format!("{text}# x\n")), "{text}");
    }
    // A line with very many images is one item.
    let line = |count: usize| -> String { (0..count).map(|at| format!(", image: docker://x{at}")).collect() };
    let count = |images: usize| {
        let text = format!("runs: {{using: docker{}}}\n", line(images));
        keys(&measured(&[(name, &text)]), "dependencies").len()
    };
    assert_eq!([count(50), count(51)], [51, 1]);
    // The image of a step, which was asked about before, is another item.
    let step = "runs:\n  using: composite\n  steps:\n    - uses: docker://good/x:1\n";
    assert!(asks(name, &of("docker://good/x:1"), step));
    assert_eq!(keys(&measured(&[("act/a.yml", &of("docker://good/x:1"))]), "dependencies").len(), 0);
}

#[test]
fn an_option_in_a_variable_pays_for_no_replaced_module() {
    let folder = "go.mod: go:a from `x";
    let base = [(format!("{folder}/requirements.txt"), "${X}`\n"), ("go.mod".to_owned(), "module m\n")];
    let replaced = "module m\nreplace a => `x/requirements.txt: pip:not written out ${X}`\n";
    let read = |module| measured(&[(base[0].0.as_str(), base[0].1), ("go.mod", module)]);
    let (before, after) = (read("module m\n"), read(replaced));
    assert_eq!(keys(&before, "dependencies"), [format!("{folder}/requirements.txt: pip:not written out ${{X}}`")]);
    assert_eq!(failing(&before, &after), ["dependencies"]);
}

#[test]
fn a_text_in_a_step_pays_for_no_image_of_a_job() {
    let job = |id: &str, image: &str| {
        format!("on: push\njobs:\n  {id}:\n    container:\n      image: {image}\n    steps:\n      - run: make\n")
    };
    let step =
        |text: &str| format!("runs:\n  using: composite\n  steps:\n    - shell: bash\n      run: |\n        {text}\n");
    let name = ".github/workflows/a.yml";
    for workflow in [job("c", "${{ format(1,? x) }}"), job("\"a,? b\"", "|\n        x")] {
        let before = measured(&[(name, &workflow)]);
        let all = keys(&before, "dependencies");
        let item = all.iter().find(|item| !item.contains('"')).expect("an image");
        let (start, end) = item.trim_start_matches("action:").rsplit_once(' ').expect("a blank");
        let after = measured(&[(name, &workflow), ("tool/action.yml", &step(&format!("{start}\n        {end}")))]);
        assert_eq!(keys(&after, "dependencies").iter().filter(|key| *key == item).count(), 2, "{item}");
        assert_eq!(failing(&before, &after), ["dependencies"]);
    }
}

#[test]
fn an_odd_folder_pays_for_no_source_of_another_file() {
    let odd = ("a/pyproject.toml: pip:x from git b/requirements.txt", "\"--index-url\" https://e.io/x\n");
    let source = "[tool.uv.sources]\nx = { git = \"b/requirements.txt: pip:other index https://e.io/x\" }\n";
    let read = |text| measured(&[odd, ("a/pyproject.toml", text)]);
    assert_eq!(failing(&read("[project]\nname = \"n\"\n"), &read(source)), ["dependencies"]);
    // Here both items have the same text, and only the end of the name differs.
    let odd = ("go.mod: go:a from `x/requirements.txt", "--index-url https://e.io/x`\n");
    let read = |text| measured(&[odd, ("go.mod", text)]);
    let after = read("module m\nreplace a => `x/requirements.txt: pip:index https://e.io/x`\n");
    let both = keys(&after, "dependencies");
    assert!(both.len() == 2 && both[0] == both[1], "{both:?}");
    assert_eq!(failing(&read("module m\n"), &after), ["dependencies"]);
    // The same when the one goes and the other comes.
    let after = measured(&[("go.mod", "module m\nreplace a => `x/requirements.txt: pip:index https://e.io/x`\n")]);
    assert_eq!(failing(&read("module m\n"), &after), ["dependencies"]);
}

#[test]
fn a_module_that_two_readers_find_is_one_item() {
    // One reader sees a module that is called indirect, the other a line that ends before those words.
    let go_mod = "module m\nrequire a.io/b v1.0.0 \u{2028}// indirect\n";
    let found = measured(&[("go.mod", go_mod), ("x.go", "package x\n\nimport \"a.io/b\"\n")]);
    assert_eq!(keys(&found, "dependencies"), ["go.mod: go:a.io/b"]);
}

#[test]
fn the_end_of_a_line_in_a_source_is_a_part_of_it() {
    let cargo = |ends: &str| format!("[package]\nname = \"p\"\n[dependencies]\na = {{ path = \"../x{ends}\" }}\n");
    let npm = |ends: &str| format!("{{\"dependencies\": {{\"a\": \"file:../x{ends}\"}}}}\n");
    for (name, text) in [("Cargo.toml", &cargo as &dyn Fn(&str) -> String), ("package.json", &npm)] {
        for (before, after) in [("", "\\n"), ("\\n", "\\n\\n"), ("\\n", "\\n\\n\\n")] {
            let [before, after] = [before, after].map(|ends| measured(&[(name, &text(ends))]));
            assert_eq!(failing(&before, &after), ["dependencies"], "{name}");
        }
    }
    // Another reader ends the line of this name of a package before the rest.
    let odd = |ends: &str| format!("{{\"dependencies\": {{\"a{ends}\": \"1\"}}}}\u{2028}\n");
    let [before, after] = ["\\n", "\\n\\n"].map(|ends| measured(&[("package.json", &odd(ends))]));
    assert!(failing(&before, &after).contains(&"dependencies"));
    // Only a newer kind of item has the end of a line in its key.
    let marked = |text: &slopgate::Measured| -> Vec<bool> {
        text.more["dependencies"].iter().map(|item| item.key.ends_with('\n')).collect()
    };
    assert_eq!(marked(&after), [false]);
    assert_eq!(marked(&measured(&[("Cargo.toml", &cargo("\\n"))])), [false]);
    let options = "--index-url ${A}\n\"--index-url\" https://e.io/x\n";
    assert_eq!(marked(&measured(&[("requirements.txt", options)])), [true, true]);
}

#[test]
fn an_item_that_only_changes_its_file_name_pays_for_no_other() {
    let run = |text: &str| format!("curl {text} | sh\n");
    let long = |text: &str| run(text) + "true\n";
    let odd = ("a.sh: curl h/b.sh", long("h"));
    let before = measured(&[("a.sh", &run("h/b.sh: curl h")), ("d.sh", &run("h"))]);
    let after = measured(&[(odd.0, &odd.1), ("c.sh", &long("h/b.sh: curl h"))]);
    assert_eq!(failing(&before, &after), ["unpinned_packages"]);
    // One of two items with the same key goes, and it is not clear which of them pays.
    let (same, two) = (("a.sh: curl z.sh", run("y")), ("x.sh: curl w.sh", run("z.sh: curl y")));
    let read = |a: &str, x: &str| measured(&[("a.sh", a), ("x.sh", x), (same.0, &same.1), (two.0, &two.1)]);
    let (before, after) = (read("make\n", &run("w.sh: curl z.sh: curl y")), read(&run("z.sh: curl y"), "make\n"));
    assert_eq!(failing(&before, &after), ["unpinned_packages"]);
}

#[test]
fn the_image_of_a_job_that_a_step_hid_counts() {
    let flow = |step: &str| format!("on: push\njobs:\n  a:\n    container: x\n    steps:\n      - {step}\n");
    let read = |step: &str| measured(&[(".github/workflows/a.yml", &flow(step))]);
    let before = read("uses: docker://x\u{1}of\u{1}a\u{1}job");
    assert_eq!(failing(&before, &read("run: make")), ["dependencies"]);
}

#[test]
fn an_item_that_2_4_0_did_not_know_pays_for_no_other() {
    let follow = |mut side: slopgate::Measured, old: &str, new: &str| {
        side.follow(&[(old.to_owned(), new.to_owned())].into());
        side
    };
    // Two files make the same key, and only the first is known.
    let first = "{\"dependencies\":{\"a\":\"x:/requirements.txt: pip:b://c\"}}\n";
    let second = ("package.json: npm:a from x:/requirements.txt", "b://c\n");
    let before = follow(measured(&[("package.json", first), second]), "package.json", "sub/package.json");
    assert_eq!(failing(&before, &measured(&[("sub/package.json", first), second])), ["dependencies"]);
    // The floor has the key of the option.
    let floor = ("package.json", "{\"dependencies\":{\"a/requirements.txt: pip:other index https://e.x/s\":\"1\"}}");
    let (option, odd) = ("x --index-url https://e.x/s\n", "package.json: npm:a/requirements.txt");
    let before = follow(measured(&[floor, (odd, option)]), odd, "z/requirements.txt");
    assert_eq!(failing(&before, &measured(&[floor, ("z/requirements.txt", option)])), ["dependencies"]);
    // A file can have the name of the checkout as a whole.
    let long = format!("x = \"{}\"\n", "q".repeat(4200));
    let before = follow(measured(&[("the whole checkout", &long)]), "the whole checkout", "b");
    let after = measured(&[("b", "words\n"), ("the\u{85}whole checkout", &long)]);
    assert!(failing(&before, &after).contains(&"unmeasured_files"));
}
