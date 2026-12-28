//! The direct dependencies that a manifest declares.

use std::collections::BTreeSet;

use toml::{Table, Value};

// The key can be quoted and can sit in a flow mapping. A container image is an action too.
re!(
    ACTION,
    r#"(?:^\s*(?:-\s+)*|[{,]\s*)["']?uses["']?\s*:\s*["']?(?:(docker://[^\s"'@,}]+?)(?::[^\s"'/@]*)?(?:[\s"',}]|$)|([^@\s"']+)@)"#
);
re!(REQUIREMENT, r"^[A-Za-z0-9][A-Za-z0-9._-]*");
re!(REQUIREMENTS_FILE, r"(requirements|constraints)[^/]*\.(txt|in)$|(^|/)requirements/[^/]+\.(txt|in)$");
re!(INDIRECT, r"//\s*indirect");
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
    let mut found = BTreeSet::new();
    let mut block: Option<&str> = None;
    for line in lines {
        let code = line.split("//").next().unwrap_or_default();
        let words: Vec<&str> = code.split_whitespace().collect();
        let direct = !INDIRECT.is_match(line);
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
        _ if format!("/{name}").contains("/workflows/") || matches!(base, "action.yml" | "action.yaml") => {
            let found = lines.iter().flat_map(|line| ACTION.captures_iter(line));
            found.filter_map(|found| Some(format!("action:{}", found.get(1).or(found.get(2))?.as_str()))).collect()
        }
        _ => BTreeSet::new(),
    }
}
