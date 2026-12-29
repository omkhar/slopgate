//! The direct dependencies that a manifest declares.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use toml::{Table, Value};

use crate::{Kind, Tracked, budget::Budget, printable};

// The key can be quoted and can sit in a flow mapping. A container image is an action too.
re!(
    ACTION,
    r#"(?:^\s*(?:-\s+)*|[{,]\s*)["']?uses["']?\s*:\s*["']?(?:(docker://[^\s"'@,}]+?)(?::[^\s"'/@]*)?(?:[\s"',}]|$)|([^@\s"']+)@)"#
);
re!(REQUIREMENT, r"^[A-Za-z0-9][A-Za-z0-9._-]*");
re!(REQUIREMENTS_FILE, r"(requirements|constraints)[^/]*\.(txt|in)$|(^|/)requirements/[^/]+\.(txt|in)$");
re!(INDIRECT, r"//\s*indirect");
// The same key, also with an anchor or a tag before it, and each key that is not written out in its line: after a question
// mark, by an alias, or in quotes with an escape.
pattern!(
    USES_KEY,
    concat!(
        r#"(?:^\s*(?:-\s+)*|[\[{,]\s*)(?:[&!](?:<[^>\s"]*>|[^\s{}\[\],"]*)\s+)*"#,
        r#"(?:["']?uses["']?\s*:(?:\s|$)|\?(?:\s|$)|\*[\w.-]+\s*:(?:\s|$)|"[^"]*\\(?:[^"]*"\s*:|$))"#
    )
);
// An action in the checkout.
pattern!(LOCAL_USE, r#"^\s*(?:-\s+)*["']?uses["']?\s*:\s+["']?(?:\.\.?|\$)/[^{},]*$"#);
// A string, a bracket, a word or a comment. Go needs no blank between them.
pattern!(GO_TOKEN, r#"//.*|"(?:\\.|[^"\\])*"|`[^`]*`|[()]|(?:/?[^\s()/])+"#);
pattern!(GO_IMPORT, r#"^\s*(?:import\s+)?(?:[\w.]+\s+)?"([^"\s]+)"\s*(?://.*)?$"#);
pattern!(GO_CODE, r"^(?:func|type|var|const)\b");
// A requirement that names its package by an address.
pattern!(
    ADDRESS,
    r"^\s*(?:(?:-e|--editable)[\s=]+)?(?:[\w.-]+\s*(?:\[[^\]]*\]\s*)?@\s*)?([A-Za-z][\w+.-]*://[^\s;#]+)"
);
pattern!(REVISION, r"\.git@[^@]*$|@[^@/]*$");
re!(SEPARATORS, r"[-_.]+");

const NPM_KEYS: [&str; 4] = ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"];
const CARGO_KEYS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// The normalised (PEP 503) name that a requirement line names; a URL or a VCS line names none.
fn pip(spec: &str) -> Option<String> {
    let spec = spec.trim();
    let name = REQUIREMENT.find(spec)?.as_str();
    let is_a_scheme = spec[name.len()..].starts_with(['+', ':', '/']);
    (!is_a_scheme).then(|| format!("pip:{}", SEPARATORS.replace_all(name, "-").to_lowercase()))
}

/// The modules of the direct requirements; tool, retract, exclude and replace blocks are skipped.
fn go_requires(lines: &[String]) -> BTreeSet<String> {
    fn blanks(line: &str) -> Vec<&str> {
        line.split("//").next().unwrap_or_default().split_whitespace().collect()
    }
    go_mod(lines, blanks, |line| !INDIRECT.is_match(line))
}

fn go_words(line: &str) -> Vec<&str> {
    let words = GO_TOKEN.find_iter(line).map(|token| token.as_str());
    words.take_while(|word| !word.starts_with("//")).collect()
}

/// The modules of the requirements that `counts`.
fn go_mod(lines: &[String], split: fn(&str) -> Vec<&str>, counts: fn(&str) -> bool) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut block: Option<&str> = None;
    for line in lines {
        let words = split(line);
        let direct = counts(line);
        let (Some(&first), Some(&last)) = (words.first(), words.last()) else { continue };
        match block {
            None if last == "(" => block = Some(first),
            None if first == "require" && direct => found.extend(words.get(1).map(|module| format!("go:{module}"))),
            Some(_) if first == ")" => block = None,
            Some("require") if direct => _ = found.insert(format!("go:{first}")),
            _ => {}
        }
    }
    found
}

/// A manifest that does not parse, or that has the wrong shape, declares none.
fn npm(text: &str) -> Option<BTreeSet<String>> {
    let data: serde_json::Value = serde_json::from_str(text).ok()?;
    let root = data.as_object()?;
    let mut found = BTreeSet::new();
    for group in NPM_KEYS.iter().filter_map(|key| root.get(*key)) {
        found.extend(group.as_object()?.keys().map(|dep| format!("npm:{dep}")));
    }
    Some(found)
}

fn strings(group: Option<&Value>) -> impl Iterator<Item = &str> {
    group.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

fn members(group: Option<&Value>) -> impl Iterator<Item = &Value> {
    group.and_then(Value::as_table).into_iter().flat_map(Table::values)
}

fn pyproject(text: &str) -> Option<BTreeSet<String>> {
    let data: Table = text.parse().ok()?;
    let project = match data.get("project") {
        Some(project) => Some(project.as_table()?),
        None => None,
    };
    let field = |key| project.and_then(|table| table.get(key));
    let build = data.get("build-system").and_then(|table| table.get("requires"));
    let specs = strings(field("dependencies"))
        .chain(members(field("optional-dependencies")).flat_map(|group| strings(Some(group))))
        .chain(members(data.get("dependency-groups")).flat_map(|group| strings(Some(group))))
        .chain(strings(build));
    Some(specs.filter_map(pip).collect())
}

fn cargo(text: &str) -> Option<BTreeSet<String>> {
    let data: Table = text.parse().ok()?;
    let mut scopes = vec![&data];
    scopes.extend(data.get("workspace").and_then(Value::as_table));
    scopes.extend(members(data.get("target")).filter_map(Value::as_table));
    let groups = scopes.iter().flat_map(|scope| CARGO_KEYS.iter().filter_map(|key| scope.get(*key)?.as_table()));
    Some(groups.flat_map(Table::keys).map(|dep| format!("cargo:{dep}")).collect())
}

fn is_workflow(name: &str, base: &str) -> bool {
    format!("/{name}").contains("/workflows/") || matches!(base, "action.yml" | "action.yaml")
}

/// The direct dependencies that one manifest declares.
pub fn dependencies(name: &str, lines: &[String]) -> BTreeSet<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let text = || lines.join("\n");
    match base {
        "go.mod" => go_requires(lines),
        "package.json" => npm(&text()).unwrap_or_default(),
        "pyproject.toml" => pyproject(&text()).unwrap_or_default(),
        "Cargo.toml" => cargo(&text()).unwrap_or_default(),
        _ if REQUIREMENTS_FILE.is_match(name) => lines.iter().filter_map(|line| pip(line)).collect(),
        _ if is_workflow(name, base) => {
            let found = lines.iter().flat_map(|line| ACTION.captures_iter(line));
            found.filter_map(|found| Some(format!("action:{}", found.get(1).or(found.get(2))?.as_str()))).collect()
        }
        _ => BTreeSet::new(),
    }
}

/// Whether `dependencies` reads a file with this name.
pub(crate) fn is_manifest(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    let named = matches!(base, "go.mod" | "package.json" | "pyproject.toml" | "Cargo.toml");
    named || REQUIREMENTS_FILE.is_match(name) || is_workflow(name, base)
}

/// Whether a `package.json` can be read. Another program may accept what does not parse here, so nothing is known of it.
pub(crate) fn is_readable(name: &str, lines: &[String]) -> bool {
    name.rsplit('/').next() != Some("package.json") || npm(&lines.join("\n")).is_some()
}

/// The actions that a workflow uses and does not name in the same line. The text has a blank after the name of the key, and
/// no name of an action has one.
fn unnamed(lines: &[String]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (number, line) in lines.iter().enumerate() {
        if USES_KEY.find_iter(line).count() > ACTION.find_iter(line).count() && !LOCAL_USE.is_match(line) {
            let next = lines[number + 1..].iter().map(|line| line.trim()).find(|line| !line.is_empty());
            found.insert(format!("action:{} {}", line.trim(), next.unwrap_or_default()));
        }
    }
    found
}

/// The dependencies that `dependencies` does not read, and some that it reads.
pub(crate) fn more(name: &str, lines: &[String]) -> BTreeSet<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    // Another revision is no other package.
    let address = |line: &String| {
        ADDRESS.captures(line).map(|found| {
            let address = &found[1];
            let end = REVISION
                .find(address)
                .map_or(address.len(), |found| found.as_str().find('@').unwrap_or(0) + found.start());
            format!("pip:{}", &address[..end])
        })
    };
    match base {
        "go.mod" => go_mod(lines, go_words, |line| !INDIRECT.is_match(line)),
        _ if REQUIREMENTS_FILE.is_match(name) => lines.iter().filter_map(address).collect(),
        _ if is_workflow(name, base) => unnamed(lines),
        _ => BTreeSet::new(),
    }
}

/// The modules that a `go.mod` calls indirect although a Go file of the module imports them, each with the name of its `go.mod`.
pub(crate) fn go_hidden<'a>(files: &'a [Tracked], budget: &Budget) -> Option<BTreeMap<String, &'a str>> {
    let mods = files.iter().filter(|file| file.kind == Kind::Config && file.name.rsplit('/').next() == Some("go.mod"));
    let mods: HashMap<&str, &Tracked> =
        mods.map(|file| (file.name.strip_suffix("go.mod").unwrap_or_default(), file)).collect();
    // The module of a file is the nearest folder above it with a `go.mod`. A path can be very deep.
    let mut nearest: HashMap<&str, Option<&str>> = HashMap::new();
    let mut imports: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.suffix == ".go") {
        let folder = file.name.rfind('/').map_or("", |at| &file.name[..=at]);
        if !nearest.contains_key(folder) {
            budget.work(folder.len() * folder.matches('/').count())?;
        }
        let mut folders = file.name.rmatch_indices('/').map(|(at, _)| &file.name[..=at]).chain([""]);
        let module = nearest.entry(folder).or_insert_with(|| folders.find(|folder| mods.contains_key(folder)));
        let Some(module) = *module else { continue };
        let head = file.lines.iter().take_while(|line| !GO_CODE.is_match(line));
        let names = head.filter_map(|line| Some(GO_IMPORT.captures(line)?.get(1)?.as_str()));
        imports.entry(module).or_default().extend(names);
    }
    let mut found = BTreeMap::new();
    for (folder, names) in imports {
        let file = mods[folder];
        let direct = go_mod(&file.lines, go_words, |line| !INDIRECT.is_match(line));
        let all = go_mod(&file.lines, go_words, |_| true);
        // The parts of a very long name would take long to look up, and no real package has one.
        for name in names.into_iter().filter(|name| name.len() <= 255 && all.len() > direct.len()) {
            budget.work((100 + name.len()) * (1 + name.matches('/').count()))?;
            // The longest module that holds the package is the one that Go takes.
            let mut holders =
                name.match_indices('/').map(|(at, _)| &name[..at]).chain([name]).map(|name| format!("go:{name}"));
            let holder = holders.rfind(|module| all.contains(module));
            if let Some(module) = holder.filter(|module| !direct.contains(module)) {
                budget.keep(100 + file.name.len() + module.len())?;
                found.insert(printable(&format!("{}: {module}", file.name)), file.name.as_str());
            }
        }
    }
    Some(found)
}
