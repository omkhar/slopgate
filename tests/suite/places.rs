//! Where packages come from, in files that say nothing else: a registry, a list under another name, a Dockerfile.

use crate::common::{Files, Repo, failing, keys, measured};

/// Whether the change from the first files to the second needs a decision about a dependency, and nothing else.
fn asks(before: Files, after: Files) -> bool {
    let found = failing(&measured(before), &measured(after));
    assert!(found.is_empty() || found == ["dependencies"], "{found:?} {after:?}");
    !found.is_empty()
}

/// The same for one file.
fn changed(name: &str, before: &str, after: &str) -> bool {
    asks(&[(name, before)], &[(name, after)])
}

/// What counts, without the words that keep an item of a file that another one names apart.
fn found(files: Files) -> String {
    keys(&measured(files), "dependencies").join(" | ").replace(" in a file that another one names", "")
}

#[test]
fn another_registry_of_npm_counts() {
    for (name, before, after) in [
        (".npmrc", "", "registry=https://b.io/npm/\n"),
        ("sub/.npmrc", "registry=https://b.io/npm/\n", "registry = \"https://c.io/npm/\"\n"),
        (".npmrc", "registry=http://10.0.0.1/\n", "registry=http://10.0.0.2/\n"),
        // One scope is not all packages.
        (".npmrc", "@b:registry=https://b.io/\n", "registry=https://b.io/\n"),
        (".npmrc", "; registry=https://b.io/\n", "registry=https://b.io/\n"),
        (".npmrc", "a=b # https://b.io/\n", "a=b\nregistry=https://b.io/\n"),
        (".npmrc", "", "registry=${A}\n"),
        (".npmrc", "", "registry=http:\\\\b.io\n"),
        (".npmrc", "", "\"r\\u0065gistry\"=http:b.io\n"),
        (".npmrc", "", "a=b\rregistry=https://b.io/\n"),
        (".npmrc", "", "disturl=https://b.io/headers\n"),
        (".npmrc", "", "registry=https://registry.npmjs.org.b.io/\n"),
        (".npmrc", "", "registry=https://registry.npmjs.org/b\n"),
        (".yarnrc", "", "registry \"https://b.io/npm\"\n"),
        (".yarnrc.yml", "nodeLinker: a\n", "nodeLinker: a\nnpmRegistryServer: \"https://b.io\"\n"),
        (".yarnrc.yml", "", "npmRegistryServer:\n  \"https:\\/\\/b.io\"\n"),
        (".yarnrc.yml", "", "npmRegistryServer: ${A:-b}\n"),
        (".yarnrc.yml", "a:\n  b:\n    npmRegistryServer: http://b.io\n", "npmRegistryServer: http://b.io\n"),
        (".yarnrc.yml", "", "plugins:\n  - path: a.cjs\n    spec: \"https://b.io/a.js\"\n"),
        (".npmrc", "", "proxy=http://127.0.0.1:1\rregistry=https://b.io/\n"),
        (".npmrc", "", "my-proxy=http://b.io/\n"),
        (".yarnrc.yml", "", "httpProxy: \"http://127.0.0.1:1\"\nnpmRegistryServer: \"https://b.io\"\n"),
        (".yarnrc.yml", "", "{httpProxy: \"http://127.0.0.1:1\", npmRegistryServer: \"https://b.io\"}\n"),
    ] {
        assert!(changed(name, before, after), "{before} {after}");
    }
    for (name, before, after) in [
        (".npmrc", "", "registry=https://registry.npmjs.org/ # x\n"),
        (".npmrc", "registry=https://b.io/\n", "registry=https://registry.npmjs.org\n"),
        (".npmrc", "", "# registry=https://b.io/\n  ; https://b.io/\nsave-exact=true\nreplace-registry-host=never\n"),
        (".npmrc", "", "//npm.pkg.github.com/:_authToken=${A}\n//b.io/registry/:_authToken=${A}\n"),
        (".npmrc", "registry=https://b.io/\n", "registry=\"https://b.io/\" \nengine-strict=true\n"),
        (".yarnrc.yml", "yarnPath: .yarn/releases/yarn-4.1.0.cjs\n", "yarnPath: .yarn/releases/yarn-4.2.0.cjs\n"),
        (".yarnrc.yml", "", "npmRegistryServer: \"https://registry.yarnpkg.com\"\n"),
        (".npmrc", "", "registry=https://registry.npmjs.com/\n"),
        (".yarnrc.yml", "", "approvedGitRepositories:\n  - \"https://github.com/a/b.git\"\n  - ssh://git@b.io/a\n"),
        (".yarnrc.yml", "", "npmRegistries:\n  \"https://registry.npmjs.org\":\n    npmAlwaysAuth: true\n"),
        (".yarnrc.yml", "spec: \"https://b.io/v/1.0.0/a.js\"\n", "spec: \"https://b.io/v/1.1.0/a.js\"\n"),
        (".yarnrc.yml", "", "httpProxy: \"http://127.0.0.1:1\"\nhttpsProxy: 'socks5://b.io:1'\n"),
        (".npmrc", "", "proxy=http://127.0.0.1:1/\nhttps-proxy = http://b.io:1\n"),
        (".yarnrc", "", "https-proxy \"http://b.io:1\"\n"),
        ("tests/.npmrc", "", "registry=https://b.io/\n"),
        ("a.yml", "", "registry: https://b.io/\n"),
    ] {
        assert!(!changed(name, before, after), "{before} {after}");
    }
    assert_eq!(
        found(&[(".npmrc", "@b:registry='https://b.io/a/'\n")]),
        ".npmrc: npm:index @b:registry=https://b.io/a/"
    );
}

#[test]
fn another_registry_of_cargo_counts() {
    let source = |name: &str| format!("[source.crates-io]\nreplace-with = \"{name}\"\n");
    let of = |line: &str| format!("{}[source.b]\n{line}\n", source("b"));
    for (name, before, after) in [
        (".cargo/config.toml", String::new(), source("b")),
        (".cargo/config", source("b"), source("c")),
        ("a/.cargo/config.toml", source("b"), of("registry = \"sparse+https://b.io/\"")),
        (".cargo/config.toml", of("git = \"https://b.io/a\""), of("git = \"https://c.io/a\"")),
        (".cargo/config.toml", of(""), of("directory = \"vendor\"")),
        (".cargo/config.toml", of(""), of("local-registry = \"a\"")),
        (".cargo/config.toml", String::new(), "[registries.b]\nindex = \"https://b.io/a\"\n".to_owned()),
        (".cargo/config.toml", String::new(), "registry.default = \"b\"\n".to_owned()),
        (".cargo/config.toml", String::new(), "[patch.crates-io]\na = { git = \"https://b.io/a\" }\n".to_owned()),
    ] {
        assert!(changed(name, &before, &after), "{before} {after}");
    }
    for (name, before, after) in [
        (".cargo/config.toml", String::new(), "[registries.crates-io]\nprotocol = \"sparse\"\n".to_owned()),
        (".cargo/config.toml", String::new(), "[build]\nrustflags = [\"a\"]\n[alias]\nregistry = \"b\"\n".to_owned()),
        (".cargo/config.toml", of("git = \"b\"\nrev = \"1\""), of("git = \"b\"\nrev = \"2\"")),
        ("config.toml", String::new(), source("b")),
    ] {
        assert!(!changed(name, &before, &after), "{before} {after}");
    }
    assert_eq!(
        found(&[(".cargo/config.toml", &source("b"))]),
        ".cargo/config.toml: cargo setting:crates-io from replace-with b"
    );
}

#[test]
fn a_replacement_in_a_go_work_counts() {
    let work = |line: &str| format!("go 1.24\n\nuse (\n\t.\n\t./a\n)\n{line}\n");
    let replaced = work("replace b.io/a => c.io/a v1.0.0");
    assert!(changed("go.work", &work(""), &replaced));
    assert!(changed("a/go.work", &replaced, &work("replace (\n\tb.io/a v1.0.0 => ../b\n)")));
    assert!(!changed("go.work", &replaced, &work("replace b.io/a => c.io/a v1.1.0")));
    assert!(!changed("go.work", &work(""), &work("use ./b")));
    assert!(!changed("tests/go.work", &work(""), &replaced));
    // No other file with this ending is read.
    for name in ["a.work", ".github/a.work"] {
        assert_eq!(keys(&measured(&[(name, &"a".repeat(5000))]), "unmeasured_files").len(), 0, "{name}");
    }
    // Its lines are no part of the floor.
    let head = measured(&[("go.work", &replaced)]);
    assert_eq!((head.of("dependencies").len(), head.more["dependencies"].len()), (0, 1));
}

#[test]
fn a_package_of_poetry_counts() {
    let poetry =
        |text: &str| format!("[tool.poetry]\nname = \"x\"\n[tool.poetry.dependencies]\npython = \"^3.12\"\n{text}\n");
    let index = |name: &str, url: &str| poetry(&format!("[[tool.poetry.source]]\nname = \"{name}\"\nurl = \"{url}\""));
    let group = "[tool.poetry.group.dev.dependencies]\na = \"1\"";
    for (before, after) in [
        (poetry(""), poetry("a = \"^1.0\"")),
        (poetry(""), poetry(group)),
        (poetry(""), poetry("[tool.poetry.dev-dependencies]\na = \"1\"")),
        (poetry("a = \"1\""), poetry("b = \"1\"")),
        (poetry("a = \"1\""), poetry("a = { git = \"https://b.io/a\" }")),
        (poetry("a = \"1\""), poetry("a = { url = \"https://b.io/a.whl\" }")),
        (poetry("a = \"1\""), poetry("a = { version = \"1\", source = \"b\" }")),
        (poetry("a = \"1\""), poetry("a = [{ version = \"1\" }, { path = \"../a\" }]")),
        (poetry(""), index("b", "https://b.io/simple")),
        (index("b", "https://b.io/simple"), index("b", "https://c.io/simple")),
        (index("b", "https://b.io/simple"), index("c", "https://b.io/simple")),
        // The same name in the other table is another item, also when that table cannot be read.
        (format!("[project]\ndependencies = [\"a\"]\n{}", poetry("")), poetry("a = \"1\"")),
        (format!("project = 1\n{}", poetry("")), format!("project = 1\n{}", poetry("a = \"1\""))),
    ] {
        assert!(changed("pyproject.toml", &before, &after), "{before} {after}");
    }
    for (before, after) in [
        (poetry(""), index("pypi-public", "https://pypi.org/simple/")),
        (poetry(""), index("pypi-public", "https://pypi.org/simple")),
        (poetry("a = { version = \"1\", source = \"b\" }"), poetry("a = { version = \"1\", source = \"PyPI\" }")),
        (poetry("a = \"^1.0\""), poetry("A = { version = \"^2.0\", extras = [\"b\"] }")),
        (poetry("a = \"1\""), poetry(group)),
        (
            poetry("a = { git = \"https://b.io/a\", tag = \"1\" }"),
            poetry("a = { git = \"https://b.io/a\", rev = \"2\" }"),
        ),
        (poetry(""), poetry("[[tool.poetry.source]]\nname = \"PyPI\"\npriority = \"primary\"")),
    ] {
        assert!(!changed("pyproject.toml", &before, &after), "{before} {after}");
    }
    assert_eq!(found(&[("pyproject.toml", &poetry("A_b = \"1\""))]), "pyproject.toml: pip:a-b of Poetry");
    assert!(found(&[("pyproject.toml", &index("b", "http://b.io/"))]).ends_with("poetry:index b http://b.io/"));
}

#[test]
fn a_list_of_requirements_under_another_name_counts() {
    let both = |line: &str, list: &str| {
        let (root, line) = ("requirements.txt", format!("{line}\n"));
        found(&[(root, &line), ("dev.txt", list), ("a b.txt", "z\n"), ("sub/in", "b\n")])
    };
    for line in [
        "-r dev.txt",
        "-rdev.txt",
        "  -c ./dev.txt # x",
        "--requirement=dev.txt",
        "--constraint 'dev.txt'",
        "--req ../sub/../dev.txt",
        "--pre -r dev.txt",
    ] {
        assert_eq!(both(line, "a==1\n"), "dev.txt: pip:a", "{line}");
    }
    for line in ["# -r dev.txt", "  # -r dev.txt", "-r other.txt", "--require-hashes", "-e dev.txt"] {
        assert_eq!(both(line, "a==1\n"), "", "{line}");
    }
    // A list goes on in others, in any circle, and has all that a list can have.
    assert_eq!(
        both("-r dev.txt", "-r sub/in\n-c dev.txt\n-r requirements.txt\n-i https://b.io/a\n"),
        "dev.txt: pip:index https://b.io/a | sub/in: pip:b"
    );
    assert_eq!(
        found(&[("a/requirements/dev.in", "-r ../x.in\n"), ("a/x.in", "b\n"), ("x.in", "c\n")]),
        "a/x.in: pip:b"
    );
    assert_eq!(
        found(&[("requirements.txt", "-r dev.txt\n"), ("dev.txt", "a\rb\n")]),
        "dev.txt: pip:a | dev.txt: pip:b"
    );
    assert_eq!(found(&[("requirements.txt", "# x\r-r dev.txt\n"), ("dev.txt", "a\n")]), "dev.txt: pip:a");
    assert_eq!(found(&[("a.txt", "-r b.txt\n"), ("b.txt", "a\n")]), "");
    // A test names no list, and a list there is not read.
    assert_eq!(found(&[("tests/requirements.txt", "-r ../b.txt\n"), ("b.txt", "a\n")]), "");
    assert_eq!(found(&[("requirements.txt", "-r tests/b.txt\n"), ("tests/b.txt", "a\n")]), "");
    // The list keeps what it has under its own name.
    let npm = [("requirements.txt", "-r .npmrc\n"), (".npmrc", "registry=http://b.io\n")];
    assert!(found(&npm).contains("npm:index registry=http://b.io"));
    let root = ("requirements.txt", "-r dev.txt\n");
    assert!(!asks(&[root, ("dev.txt", "a==1\n")], &[root, ("dev.txt", "a==2\n")]));
    assert!(asks(&[root, ("dev.txt", "a==1\n")], &[root, ("dev.txt", "a==1\nb\n")]));
    // The names of the floor stay in the floor.
    let head = measured(&[("requirements.txt", "a\n-r requirements-b.txt\n"), ("requirements-b.txt", "b\n")]);
    assert_eq!((head.of("dependencies").len(), head.more.get("dependencies").map_or(0, Vec::len)), (2, 0));
}

#[test]
fn the_dockerfile_of_an_action_counts() {
    let action = |image: &str| format!("runs:\n  using: docker\n  image: {image}\n");
    let of = |text: &str| found(&[("act/action.yml", &action("Dockerfile")), ("act/Dockerfile", text)]);
    for (text, images) in [
        ("FROM node:20-slim\n", "node"),
        ("  from --platform=linux/amd64 b.io:5000/a/node:20@sha256:ab AS x\n", "b.io:5000/a/node"),
        ("FROM node AS One\nFROM one\nCOPY --from=ONE a b\nCOPY --chown=a --from=0 a b\nFROM scratch\n", "node"),
        ("FROM scratch\nCOPY --from=evil/x:1 as one\nFROM one\n", "evil/x | one"),
        ("# FROM a\nRUN echo from b\nCOPY a b\n", ""),
    ] {
        let expected: Vec<String> = images
            .split(" | ")
            .filter(|image| !image.is_empty())
            .map(|image| format!("act/Dockerfile: docker:{image}"))
            .collect();
        assert_eq!(of(text), expected.join(" | "), "{text}");
    }
    let named = |action_file: &str, image: &str, file: &str| {
        !found(&[(action_file, &action(image)), (file, "FROM node\n")]).is_empty()
    };
    assert!(named("action.yaml", "'docker/a.txt' # x", "docker/a.txt"));
    assert!(named(".github/actions/a/action.yml", "../../../Dockerfile", "Dockerfile"));
    assert!(!named("act/action.yml", "Dockerfile", "Dockerfile"));
    assert!(!named("act/other.yml", "Dockerfile", "act/Dockerfile"));
    // A file can be both.
    let both = [("action.yml", &*action("a.txt")), ("a.txt", "FROM node\n"), ("requirements.txt", "-r a.txt\n")];
    assert_eq!(found(&both), "a.txt: docker:node | a.txt: pip:from");
    let with = |text: &str| measured(&[("action.yml", &action("Dockerfile")), ("Dockerfile", text)]);
    assert_eq!(failing(&with("FROM node:18\n"), &with("FROM node:20@sha256:ab\n")), [""; 0]);
    assert_eq!(failing(&with("FROM node:18\n"), &with("FROM evil/node:18\n")), ["dependencies"]);
}

#[test]
fn many_lists_in_a_deep_folder_cost_what_they_take() {
    let folder = "a/".repeat(1000);
    let lists = "-r b\n".repeat(20_000);
    let repo = Repo::new(&[(&format!("{folder}requirements.txt"), &lists), (&format!("{folder}b"), "c\n")]);
    let cut = |work: usize| {
        let found = slopgate::measure_within(&repo.root, &slopgate::Tools::default(), work, 700_000_000);
        keys(&found.expect("the checkout is measured"), "unmeasured_files").len()
    };
    // The lines cost 8 million, and to look for the files that they name costs 122 million.
    assert_eq!([cut(135_000_000), cut(125_000_000)], [0, 1]);
}

#[test]
fn a_place_that_only_this_version_reads_pays_for_no_older_one() {
    let git = "git = \"https://b.io/foo\"";
    let cargo = |more: &str| format!("[package]\nname = \"a\"\n[dependencies]\nfoo = \"1\"\n{more}\n");
    let step = "- uses: !!str b/x@main # ,uses:a/b@v1";
    let flow = |script: &str, end: &str| {
        format!("jobs:\n  a:\n    steps:\n      - run: |\n          cat <<E\n          {script}\n          E\n{end}")
    };
    let split = |script: &str, end: &str| format!("jobs:\n  a:\n    steps:\n{script}{end}");
    let (one, two) = ("- {name: '{\"uses\":x',", "&k uses: b/a@v1}");
    let uv = format!("[tool.uv.sources]\nfoo = {{ {git} }}\n");
    for (name, base, head) in [
        ("Cargo.toml", cargo(&format!("[source.foo]\n{git}")), cargo(&format!("[patch.crates-io]\nfoo = {{ {git} }}"))),
        ("Cargo.toml", cargo(&format!("[registries.foo]\n{git}")), cargo(&format!("[replace]\nfoo = {{ {git} }}"))),
        (
            "Cargo.toml",
            cargo(&format!("[patch.x]\nfoo = {{ {git} }}")),
            cargo("").replace("\"1\"", &format!("{{ {git} }}")),
        ),
        (
            ".github/workflows/w.yml",
            flow(step, ""),
            flow(",uses:a/b@v1", "      - uses:\n          !!str b/x@main # ,uses:a/b@v1 E\n"),
        ),
        (
            ".github/workflows/w.yml",
            split("      - run: |\n", &format!("          {one}\n          {two} - run: echo\n")),
            split(&format!("      {one} {two}\n"), "      - run: echo\n"),
        ),
    ] {
        assert!(changed(name, &base, &head), "{base}\n{head}");
    }
    // The count of the floor stays, because another dependency goes.
    let base = measured(&[("requirements.txt", "a==1\n"), ("pyproject.toml", &format!("project = 1\n{uv}"))]);
    let head = measured(&[("pyproject.toml", &format!("[project]\nname = \"a\"\ndependencies = [\"foo\"]\n{uv}"))]);
    assert_eq!(failing(&base, &head), ["dependencies"]);
    let (one, list) = ("a==1 --global-option \" -r notes.txt\"\n", "git+https://b.io/x\n");
    let base = measured(&[("requirements.txt", one), ("notes.txt", list)]);
    let head = measured(&[("requirements.txt", one), ("requirements-n.txt", list)]);
    assert!(failing(&base, &head).contains(&"dependencies"));
    let patch = cargo(&format!("[patch.crates-io]\nfoo = {{ {git} }}"));
    let work = "replace b.io/a => ../a\n";
    for (old, new, text) in [(".cargo/config.toml", "Cargo.toml", patch.as_str()), ("go.work", "go.mod", work)] {
        assert!(failing(&measured(&[(old, text)]), &measured(&[(new, text)])).contains(&"dependencies"), "{old}");
    }
    // A name and what follows it, because this file has no mark itself.
    for (mark, rest) in [("// revive", ":disable"), ("// lgtm", "[a]"), ("go install b.io/a", "@latest")] {
        let work = measured(&[("go.work", &format!("{mark}{rest}\n"))]);
        assert!(work.more.values().all(Vec::is_empty), "{mark}{rest}");
    }
    let root = ("requirements.txt", "-r notes.txt\n");
    let (named, own) = (measured(&[root, ("notes.txt", "${A}\n")]), measured(&[("requirements-n.txt", "${A}\n")]));
    assert!(!keys(&named, "dependencies").is_empty());
    assert_eq!(failing(&named, &own), ["dependencies"]);
    // One that two lists name counts one time.
    let twice = measured(&[("requirements.txt", "-r requirements-n.txt\n"), ("requirements-n.txt", list)]);
    assert_eq!(keys(&twice, "dependencies"), ["requirements-n.txt: pip:git+https://b.io/x"]);
}

#[test]
fn only_an_item_that_version_2_5_0_has_too_goes_without_the_mark_of_a_newer_one() {
    let git = "{ git = \"https://b.io/x\" }";
    let flow = |line: &str| format!("jobs:\n  a:\n    steps:\n      - {line}\n");
    for (name, text, is_new) in [
        ("Cargo.toml", format!("[dependencies]\na = {git}\n"), false),
        ("Cargo.toml", format!("[patch.x]\na = {git}\n"), false),
        ("Cargo.toml", "[dependencies]\na = { directory = \"b\" }\n".to_owned(), true),
        ("Cargo.toml", format!("[source]\na = {git}\n"), true),
        (".cargo/config.toml", format!("[dependencies]\na = {git}\n"), true),
        (".cargo/config", format!("[patch.x]\na = {git}\n"), true),
        ("go.work", "replace b.io/a => ../a\n".to_owned(), true),
        ("pyproject.toml", format!("[tool.uv.sources]\na = {git}\n"), false),
        ("pyproject.toml", format!("project = 1\n[tool.uv.sources]\na = {git}\n"), true),
        (".github/workflows/a.yml", flow("uses: !!str b/x@main"), false),
        (".github/workflows/a.yml", flow("{a: 1, uses: c/d@v1, b: 2, uses: e}"), false),
        (".github/workflows/a.yml", flow("{\"uses\":b}"), true),
        (".github/workflows/a.yml", flow("uses: !!str b/x@main # ,uses:a/b@v1"), true),
    ] {
        let found = measured(&[(name, &text)]);
        let items = &found.more["dependencies"];
        assert!(!items.is_empty(), "{text}");
        for item in items {
            assert_eq!(item.key.ends_with('\n') && !item.key.ends_with("\n\n"), is_new, "{text}{:?}", item.key);
        }
    }
}

#[test]
fn a_workflow_with_the_name_of_other_settings_is_a_workflow() {
    let flow = |step: &str| format!("jobs:\n  a:\n    steps:\n      - run: a\n{step}");
    for name in [".yarnrc.yml", ".yarnrc", ".npmrc", ".cargo/config", ".cargo/config.toml", "a.yml"] {
        let name = format!(".github/workflows/{name}");
        for step in
            ["      - uses:\n          b/x@v1\n", "      - \"us\\u0065s\": b/x@v1\n", "      - ${{ 'uses' }}: b/x@v1\n"]
        {
            assert!(changed(&name, &flow(""), &flow(step)), "{name} {step}");
        }
    }
    // In another folder of that name the settings are still settings.
    for folder in ["a/workflows", "workflows"] {
        for (name, line) in [
            (".npmrc", "registry=https://b.io/"),
            (".yarnrc.yml", "npmRegistryServer: https://b.io/"),
            (".cargo/config.toml", "[source.a]\nregistry = \"https://b.io/i\""),
        ] {
            assert!(changed(&format!("{folder}/{name}"), "\n", &format!("{line}\n")), "{folder}/{name}");
        }
    }
}
