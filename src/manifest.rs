//! The direct dependencies that a manifest declares.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use toml::{Table, Value};

use crate::{
    Item, Kind, LATER, Tracked,
    budget::Budget,
    digest, hash,
    more::{LINE_ENDS, unescaped},
    piece::LIMIT,
    printable,
};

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
        r#"(?:["']?uses["']?\s*:(?:\s|$)|["']uses["']\s*:|\?(?:\s|$)|\*[\w.-]+\s*:(?:\s|$)|"[^"]*\\(?:[^"]*"\s*:|$))"#
    )
);
// The same as version 2.5.0 has it. It never changes, because it says which items that version has too.
pattern!(
    OLD_USES_KEY,
    concat!(
        r#"(?:^\s*(?:-\s+)*|[\[{,]\s*)(?:[&!](?:<[^>\s"]*>|[^\s{}\[\],"]*)\s+)*"#,
        r#"(?:["']?uses["']?\s*:(?:\s|$)|\?(?:\s|$)|\*[\w.-]+\s*:(?:\s|$)|"[^"]*\\(?:[^"]*"\s*:|$))"#
    )
);
// GitHub reads a text in an expression as the key itself. In quotes and brackets it can go on in the next line.
pattern!(
    EXPRESSION_KEY,
    r#"(?:^\s*(?:-\s+)*|[\[{,]\s*)(?:[&!]\S*\s+)*(?:["']?\$\{\{\s*'[^}]*\}\}["']?\s*:|["']\$\{\{[^}]*$)"#
);
// What follows the name of an action.
pattern!(REFERENCE, r#"^[^\s"',}]+"#);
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
// An option with an address: another index, or another list of requirements.
pattern!(OPTION_ADDRESS, r"^\s*-(?:-[\w-]+|\w)[\s=]*([A-Za-z][\w+.-]*://\S+)");
pattern!(ANY_OPTION, r"(?:^|\s)-(?:-[\w-]+|\w)[\s=]*([A-Za-z][\w+.-]*://\S+)");
pattern!(VERSION, r"\d+(?:\.\d+)+[\w.+-]*");
// Another list of requirements, or the file from which the image of an action is built. What names no file does no harm.
pattern!(LIST, r"(?:^|\s)-(?:[rc]|-req\w*|-con\w*)[\s=]*([^\s=]\S*)");
pattern!(BUILT, r#"^\s*["']?image["']?\s*:\s+["']?([\w./-]+)["']?\s*(?:#.*)?$"#);
// What says in a table of TOML that a package, or a registry, is not the usual one of this name.
/// Those of version 2.5.0. They never change, because they say which items that version has too.
const OLD_SOURCE_KEYS: [&str; 7] = ["git", "path", "url", "registry", "registry-index", "index", "package"];
pattern!(
    SOURCE_KEY,
    r"^(?:git|path|url|registry|registry-index|index|package|source|replace-with|directory|local-registry|default)$"
);
// An image in a Dockerfile, and the name of a stage, which is no image.
pattern!(FROM, r"(?i)^\s*(?:from\s+(?:--\S+\s+)*(\S+)(?:\s+as\s+(\S+))?|copy\s.*?--from=(\S+))");
// A line without quotes that sets a registry of npm or has an address, and one that sets the usual registry.
pattern!(REGISTRY, r"(?i)registry\w*\s*[=:]\s*\S|://");
// It names no place for packages.
pattern!(PROXY, r"(?i)^\s*(?:https?-?)?proxy(?:\s*[=:]\s*|\s+)\w+://\S*\s*$");
pattern!(USUAL, r"https://registry\.(?:npmjs\.(?:org|com)|yarnpkg\.com)/?:?$|^\s*-\s+[\w+]+://");
re!(SEPARATORS, r"[-_.]+");

const NPM_KEYS: [&str; 4] = ["dependencies", "devDependencies", "peerDependencies", "optionalDependencies"];
const CARGO_KEYS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
/// Stand for the name of a file that another one names. No tracked file has a name that starts so.
const LISTED: &str = "/requirements.txt";
const DOCKERFILE: &str = "/Dockerfile";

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
    go_mod(lines, blanks, required)
}

fn required(verb: &str, args: &[&str], line: &str) -> Option<String> {
    let module = args.first().filter(|_| verb == "require" && !INDIRECT.is_match(line))?;
    Some(format!("go:{module}"))
}

/// The module that stands in for another one.
fn replaced(verb: &str, args: &[&str], _: &str) -> Option<String> {
    let arrow = args.iter().position(|word| word.starts_with("=>")).filter(|_| verb == "replace")?;
    let target = Some(&args[arrow][2..]).filter(|target| !target.is_empty()).or(args.get(arrow + 1).copied())?;
    Some(format!("go:{} from {target}", args[0]))
}

fn go_words(line: &str) -> Vec<&str> {
    let words = GO_TOKEN.find_iter(line).map(|token| token.as_str());
    words.take_while(|word| !word.starts_with("//")).collect()
}

/// What `read` finds in the verb, its words and the line of each entry.
fn go_mod(
    lines: &[String],
    split: fn(&str) -> Vec<&str>,
    read: fn(&str, &[&str], &str) -> Option<String>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut block: Option<&str> = None;
    for line in lines {
        let words = split(line);
        let (Some(&first), Some(&last)) = (words.first(), words.last()) else { continue };
        match block {
            None if last == "(" => block = Some(first),
            None => found.extend(read(first, &words[1..], line)),
            Some(_) if first == ")" => block = None,
            Some(verb) => found.extend(read(verb, &words, line)),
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

fn entries(group: Option<&Value>) -> impl Iterator<Item = (&String, &Value)> {
    group.and_then(Value::as_table).into_iter().flatten()
}

fn members(group: Option<&Value>) -> impl Iterator<Item = &Value> {
    entries(group).map(|(_, value)| value)
}

/// The requirements of a `pyproject.toml`.
fn requires(data: &Table) -> Option<impl Iterator<Item = &str>> {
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
    Some(specs)
}

/// The dependencies of a `Cargo.toml`.
fn crates(data: &Table) -> impl Iterator<Item = (&String, &Value)> {
    let mut scopes = vec![data];
    scopes.extend(data.get("workspace").and_then(Value::as_table));
    scopes.extend(members(data.get("target")).filter_map(Value::as_table));
    let groups = scopes.into_iter().flat_map(|scope| CARGO_KEYS.iter().filter_map(|key| scope.get(*key)?.as_table()));
    groups.flatten()
}

/// Where a package comes from, without what another version of it changes.
fn origin(address: &str) -> String {
    if address.len() >= LIMIT {
        return format!("{:016x}", hash(address));
    }
    let address = address.split('#').next().unwrap_or_default();
    // A number in the name of the host is no version.
    let host = match address.contains("://") {
        true => address.match_indices('/').nth(2).map_or(address.len(), |(at, _)| at),
        false => address.rfind(':').map_or(0, |at| at + 1),
    };
    let (host, path) = address.split_at(host);
    // `/@scope` is no revision.
    let revision = path.rmatch_indices('@').find(|(at, _)| *at > 0 && !path[..*at].ends_with('/'));
    let (path, revision) = path.split_at(revision.map_or(path.len(), |(at, _)| at));
    format!("{host}{}{}", VERSION.replace_all(path, "*"), climbing(revision))
}

/// What stands after a package in an address, when it can lead to another one: up from its folder.
fn climbing(revision: &str) -> String {
    if revision.contains("..") || revision.contains('%') { format!("# {revision}") } else { String::new() }
}

/// The name without a blank, so that it cannot hold the text of another item.
fn word(name: &str) -> String {
    name.replace('\\', "\\\\").replace(' ', "\\_")
}

/// The text without the comment at its end.
pub(crate) fn uncommented(text: &str) -> &str {
    let comment = text.match_indices('#').find(|(at, _)| text[..*at].ends_with([' ', '\t']));
    comment.map_or(text, |(at, _)| &text[..at])
}

/// The packages of npm that do not come from the registry under their own name, also deep in a list of overrides.
fn npm_sources(name: &str, value: &serde_json::Value, found: &mut BTreeSet<String>) {
    match value {
        // A package of the same repository, and `npm:` with its own name, which is the usual package.
        serde_json::Value::String(spec) if spec.starts_with("workspace:") => {}
        serde_json::Value::String(spec)
            if spec.contains([':', '/'])
                && spec
                    .strip_prefix("npm:")
                    .and_then(|spec| spec.strip_prefix(name))
                    .is_none_or(|rest| !rest.is_empty() && !rest.starts_with('@')) =>
        {
            found.insert(format!("npm:{} from {}", word(name), origin(spec)));
        }
        serde_json::Value::Object(of) => of.iter().for_each(|(name, value)| npm_sources(name, value, found)),
        _ => {}
    }
}

/// The same for a table of a TOML file.
/// Each has whether version 2.5.0 knows its key.
fn table_sources<'a>(kind: &str, of: impl Iterator<Item = (&'a String, &'a Value)>) -> BTreeSet<(String, bool)> {
    let mut found = BTreeSet::new();
    for (name, value) in of {
        // One package can have a list of them, each for another system.
        for value in value.as_array().map_or(std::slice::from_ref(value), Vec::as_slice) {
            for (key, source) in entries(Some(value)).filter(|(key, _)| SOURCE_KEY.is_match(key)) {
                let source = source.as_str().map(origin);
                let is_old = OLD_SOURCE_KEYS.contains(&key.as_str());
                found.extend(source.map(|source| (format!("{kind}:{} from {key} {source}", word(name)), is_old)));
            }
        }
    }
    found
}

/// The dependencies of a manifest that do not come from the usual registry, each with its source.
fn sources(base: &str, text: &str) -> Option<BTreeSet<String>> {
    // Only a newer kind of item ends as a line does, and a name or an address can hold such an end.
    let newer = |source: String| printable(&source) + "\n";
    // Version 2.4.0 finds these with the text of another kind.
    let later = |source: String| printable(&source) + LATER;
    let marked = |(source, is_old): (String, bool), end| printable(&source) + if is_old { end } else { "\n" };
    if base == "package.json" {
        let data: serde_json::Value = serde_json::from_str(text).ok()?;
        let overrides = [&data["overrides"], &data["resolutions"], &data["pnpm"]["overrides"]];
        let (mut found, mut others) = (BTreeSet::new(), BTreeSet::new());
        NPM_KEYS.iter().for_each(|key| npm_sources("", &data[key], &mut found));
        overrides.into_iter().for_each(|of| npm_sources("", of, &mut others));
        return Some(found.iter().map(|source| printable(source)).chain(others.into_iter().map(later)).collect());
    }
    let data: Table = text.parse().ok()?;
    if base != "pyproject.toml" {
        let patches = members(data.get("patch")).flat_map(|of| entries(Some(of)));
        let patches = table_sources("cargo", patches.chain(entries(data.get("replace")))).into_iter();
        let settings = ["source", "registries"].into_iter().flat_map(|key| entries(data.get(key)));
        let usual = data.iter().filter(|(key, _)| *key == "registry");
        let settings =
            table_sources("cargo setting", settings.chain(usual)).into_iter().map(|source| marked(source, "\n"));
        let found = table_sources("cargo", crates(&data)).into_iter().map(|source| marked(source, ""));
        let patches = patches.map(|source| marked(source, LATER));
        return Some(found.chain(patches).chain(settings).collect());
    }
    let tool = |name: &str, key: &str| data.get("tool").and_then(|tool| tool.get(name)?.get(key));
    let specs = requires(&data);
    // Version 2.5.0 reads nothing in such a file.
    let end = if specs.is_none() { "\n" } else { "" };
    let uv = table_sources("pip", entries(tool("uv", "sources"))).into_iter();
    let mut found: BTreeSet<String> = uv.map(|source| marked(source, end)).collect();
    found.extend(specs.into_iter().flatten().filter_map(|spec| {
        let (name, address) = spec.split_once('@')?;
        Some(printable(&format!("{} from {}", pip(name)?, origin(address.split_whitespace().next()?))) + end)
    }));
    let groups = members(tool("poetry", "group")).map(|group| group.get("dependencies"));
    let groups = groups.chain([tool("poetry", "dependencies"), tool("poetry", "dev-dependencies")]);
    let poetry: Vec<_> = groups.flat_map(entries).filter(|(name, _)| *name != "python").collect();
    found.extend(poetry.iter().filter_map(|(name, _)| Some(newer(format!("{} of Poetry", pip(name)?)))));
    let others = table_sources("poetry", poetry.into_iter()).into_iter().map(|(source, _)| source);
    found.extend(others.filter(|item| !item.to_lowercase().ends_with(" from source pypi")).map(newer));
    for index in tool("poetry", "source").and_then(Value::as_array).into_iter().flatten() {
        let text = |key| index.get(key).and_then(Value::as_str);
        let named = |url| format!("poetry:index {} {}", word(text("name").unwrap_or("")), origin(url));
        let url = text("url").filter(|url| url.trim_end_matches('/') != "https://pypi.org/simple");
        found.extend(url.map(named).map(newer));
    }
    Some(found)
}

/// The registries in the settings of npm or Yarn. The blanks before a key of YAML tell whether it is for one scope or for all.
fn registries(lines: &[String]) -> BTreeSet<String> {
    let lines = lines.iter().filter(|line| !line.trim_start().starts_with(['#', ';']));
    let bare = lines.map(|line| unescaped(uncommented(line)).replace(['"', '\'', '\\'], ""));
    let set = bare.filter(|line| REGISTRY.is_match(line) && !USUAL.is_match(line.trim_end()) && !PROXY.is_match(line));
    set.map(|line| format!("npm:index {}\n", origin(line.trim_end()))).collect()
}

/// An image without its tag and its digest.
pub(crate) fn untagged(image: &str) -> &str {
    let name = image.split('@').next().unwrap_or_default();
    let tag = name.rfind('/').unwrap_or(0);
    name[tag..].find(':').map_or(name, |at| &name[..tag + at])
}

/// The images of a Dockerfile, without the stages before them.
fn images(lines: &[String]) -> BTreeSet<String> {
    let (mut stages, mut found) = (BTreeSet::from(["scratch".to_owned()]), BTreeSet::new());
    for hit in lines.iter().filter_map(|line| FROM.captures(line)) {
        let image = hit.get(1).or(hit.get(3)).map_or("", |image| image.as_str());
        if !stages.contains(&image.to_lowercase()) && image.parse::<usize>().is_err() {
            found.insert(format!("docker:{}\n", untagged(image)));
        }
        stages.extend(hit.get(2).map(|stage| stage.as_str().to_lowercase()));
    }
    found
}

/// The files that a list of requirements or an action names, each with the names that `more` reads it by besides its own.
pub(crate) fn listed(files: &[Tracked], budget: &Budget) -> Option<HashMap<String, BTreeSet<&'static str>>> {
    let mut named: HashMap<&str, Vec<&Tracked>> = HashMap::new();
    files.iter().for_each(|file| named.entry(&file.name).or_default().push(file));
    let mut found: HashMap<String, BTreeSet<&'static str>> = HashMap::new();
    let first = files.iter().filter(|file| file.kind != Kind::Test);
    let mut open: Vec<(&Tracked, &str)> = first.map(|file| (file, file.name.as_str())).collect();
    while let Some((file, role)) = open.pop() {
        let (pattern, role) = match role.rsplit('/').next() {
            Some("action.yml" | "action.yaml") => (&BUILT, DOCKERFILE),
            _ if REQUIREMENTS_FILE.is_match(role) => (&LIST, LISTED),
            _ => continue,
        };
        let folder = file.name.rsplit_once('/').map_or("", |(folder, _)| folder);
        let lines = file.lines.iter().flat_map(|line| line.split(LINE_ENDS));
        for line in lines.filter(|line| !line.starts_with('#')) {
            let bare = uncommented(line).replace(['"', '\''], "");
            let Some(hit) = pattern.captures(&bare) else { continue };
            budget.work(100 + 3 * folder.len())?;
            let mut path = folder.to_owned();
            for part in hit[1].split('/').filter(|part| !matches!(*part, "" | ".")) {
                if part == ".." { path.truncate(path.rfind('/').unwrap_or(0)) } else { path = path + "/" + part }
            }
            let path = path.trim_start_matches('/');
            if let Some(next) = named.get(path)
                && found.entry(path.to_owned()).or_default().insert(role)
            {
                open.extend(next.iter().map(|file| (*file, role)));
            }
        }
    }
    Some(found)
}

fn is_workflow(name: &str, base: &str) -> bool {
    format!("/{name}").contains("/workflows/") || matches!(base, "action.yml" | "action.yaml")
}

/// The direct dependencies that one manifest declares.
pub fn dependencies(name: &str, lines: &[String]) -> BTreeSet<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let text = || lines.join("\n");
    let table = || text().parse::<Table>().unwrap_or_default();
    match base {
        "go.mod" => go_requires(lines),
        "package.json" => npm(&text()).unwrap_or_default(),
        "pyproject.toml" => requires(&table()).into_iter().flatten().filter_map(pip).collect(),
        "Cargo.toml" => crates(&table()).map(|(dep, _)| format!("cargo:{dep}")).collect(),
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

/// Whether this is a list of requirements by its own name.
pub(crate) fn is_list(name: &str) -> bool {
    REQUIREMENTS_FILE.is_match(name)
}

/// Whether this is a manifest of a type that version 2.1.0 does not read.
pub(crate) fn is_late(name: &str) -> bool {
    name.rsplit('/').next() == Some("go.work")
}

/// Whether this holds the settings of cargo. Version 2.5.0 does not read it.
fn is_cargo_setting(name: &str) -> bool {
    [".cargo/config", ".cargo/config.toml"].iter().any(|end| name.ends_with(end))
}

/// Whether a `package.json` can be read. Another program may accept what does not parse here, so nothing is known of it.
pub(crate) fn is_readable(name: &str, lines: &[String]) -> bool {
    name.rsplit('/').next() != Some("package.json") || npm(&lines.join("\n")).is_some()
}

/// The actions that a workflow uses and does not name in the same line. The text has a blank after the name of the key, and
/// no name of an action has one.
fn unnamed(lines: &[String]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let key = lines.iter().find(|line| line.contains("${{") && EXPRESSION_KEY.is_match(line));
    found.extend(key.map(|line| format!("action:a key is an expression {} {}\n", line.trim(), digest(lines))));
    for (number, line) in lines.iter().enumerate() {
        if !line.contains("uses") && !line.contains(['?', '*', '\\']) {
            continue;
        }
        let mut named = ACTION.find_iter(line).map(|hit| hit.start()).peekable();
        let mut unnamed = |at: usize| {
            while named.next_if(|start| *start < at).is_some() {}
            named.peek() != Some(&at)
        };
        if USES_KEY.find_iter(line).any(|hit| unnamed(hit.start())) && !LOCAL_USE.is_match(line) {
            let next = lines[number + 1..].iter().map(|line| line.trim()).find(|line| !line.is_empty());
            // Version 2.5.0 only counts both.
            let is_known = OLD_USES_KEY.find_iter(line).count() > ACTION.find_iter(line).count();
            let end = if is_known { "" } else { "\n" };
            found.insert(format!("action:{} {}{end}", line.trim(), next.unwrap_or_default()));
        }
    }
    found
}

/// The action of the gate itself.
pub(crate) const GATE: &str = "omkhar/slopgate";

/// The use of an action at a commit, a tag or a branch.
#[derive(Debug)]
pub(crate) struct Pin {
    /// In lower case, as GitHub finds it.
    pub action: String,
    pub reference: String,
    pub is_commit: bool,
    /// The numbers in the comment beside it that can be its version, without the `v`: some with a dot, some without.
    pub versions: Rc<[String]>,
    /// The name of the file in the head. The item keeps the old one.
    pub file: Rc<str>,
    /// What a report shows when this is a decision.
    pub item: Item,
    /// The same for the first use of the gate in a file, when its version goes down or is lost.
    pub lower: Option<Box<Item>>,
}

/// The versions that a comment names. A date is none, and a word like `release-v1.2.0` ends in one.
fn versions(comment: &str) -> Rc<[String]> {
    let words = comment.split(|c: char| !c.is_alphanumeric() && !".-+_".contains(c)).map(|word| word.trim_matches('.'));
    let read = |word: &str| {
        let number = word.trim_start_matches(|c: char| !c.is_ascii_digit());
        let major = number.split('.').next().filter(|major| !major.is_empty())?;
        let is_version = major.bytes().all(|byte| byte.is_ascii_digit())
            && (major.len() < number.len() || word.trim_start_matches(['v', 'V']) == number);
        is_version.then(|| number.to_owned())
    };
    words.filter_map(read).take(8).collect()
}

/// The actions that a workflow or an action uses, but not those in the checkout and no images.
pub(crate) fn pins(name: &str, lines: &[String]) -> Vec<Pin> {
    let (mut found, mut told, file) = (Vec::new(), false, Rc::from(name));
    if !is_workflow(name, name.rsplit('/').next().unwrap_or(name)) {
        return found;
    }
    for (number, line) in lines.iter().enumerate() {
        let versions = versions(&line[uncommented(line).len()..]);
        for used in ACTION.captures_iter(line) {
            let (Some(action), end) = (used.get(2), used.get_match().end()) else { continue };
            let Some(reference) = REFERENCE.find(&line[end..]) else { continue };
            let (action, reference) = (action.as_str(), reference.as_str());
            let is_commit = reference.len() == 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit());
            let text = match is_commit {
                true => format!("action:{action} is at another commit, and its version is not new"),
                false => format!("action:{action} was at a full commit and is at {reference}"),
            };
            let action = action.to_lowercase();
            let is_first = action == GATE && !std::mem::replace(&mut told, true);
            let lower =
                || Box::new(Item::at(name, number + 1, "action:the version of the gate goes down or is not known"));
            found.push(Pin {
                lower: is_first.then(lower),
                action,
                reference: if is_commit { reference.to_lowercase() } else { reference.to_owned() },
                is_commit,
                versions: Rc::clone(&versions),
                file: Rc::clone(&file),
                item: Item::at(name, number + 1, &text),
            });
        }
    }
    found
}

/// What a list of requirements does not write out: an address that a backslash splits, or an option or an address in a variable.
fn in_parts(lines: &[String], found: &mut BTreeSet<String>) {
    // The lines of one command, with the backslashes in it. A comment has a blank before it.
    let mut joined = " ".to_owned();
    for line in lines.iter().map(String::as_str).chain([""]) {
        joined += line;
        if line.ends_with('\\') && !line.trim_start().starts_with('#') {
            continue;
        }
        // The last word that is more than a backslash, and the last one of all.
        let (mut before, mut last) = (String::new(), "");
        for word in uncommented(&joined).split_whitespace() {
            let bare = word.replace(['"', '\'', '\\'], "");
            let scheme = bare.split("://").next().unwrap_or_default();
            let is_split = scheme.len() < bare.len() && (word.contains('\\') || last.ends_with('\\'));
            // A variable can also be a version, a part of a marker, a hash, the name of another list or of a feature.
            let is_held = scheme.split_once("${").is_some_and(|(head, _)| {
                let option = if head.starts_with('-') { head } else { &before };
                let is_plain = ["-r", "-c", "--r", "--c", "--h", "--no-b", "--o", "--u", "--g", "--ins"]
                    .iter()
                    .any(|name| option.starts_with(name));
                // The extras of a folder: they are no address.
                let is_extra = (option == "-e" || option.starts_with("--ed")) && head.rfind('[') > head.rfind(']');
                let is_whole = head.is_empty() && (before.is_empty() || before.ends_with('@'));
                (option.starts_with('-') && !is_plain && !is_extra) || head.contains('@') || is_whole
            });
            if is_split || is_held {
                found.insert(format!("pip:not written out {}\n", origin(&bare)));
            }
            last = word;
            before = if bare.is_empty() { before } else { bare };
        }
        " ".clone_into(&mut joined);
    }
}

/// The dependencies that `dependencies` does not read, and some that it reads.
pub(crate) fn more(name: &str, lines: &[String]) -> BTreeSet<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    // Another revision is no other package.
    let address = |line: &String| {
        let found = ADDRESS.captures(line)?;
        let address = &found[1];
        let end = REVISION.find(address).map_or(address.len(), |hit| hit.as_str().find('@').unwrap_or(0) + hit.start());
        let (address, revision) = address.split_at(end);
        Some(format!("pip:{address}{}", climbing(revision).replacen('#', " #", 1)))
    };
    // Any name can be the one of a workflow.
    let flow = || if is_workflow(name, base) { unnamed(lines) } else { BTreeSet::new() };
    match base {
        "go.mod" | "go.work" => {
            [required, replaced].into_iter().flat_map(|read| go_mod(lines, go_words, read)).collect()
        }
        "package.json" | "pyproject.toml" | "Cargo.toml" => sources(base, &lines.join("\n")).unwrap_or_default(),
        ".npmrc" | ".yarnrc" | ".yarnrc.yml" => registries(lines).into_iter().chain(flow()).collect(),
        "config" | "config.toml" if is_cargo_setting(name) => {
            let found = sources(base, &lines.join("\n")).unwrap_or_default();
            // Version 2.5.0 does not read these, so none pays for one of it in a file with another name.
            found.into_iter().map(|dep| dep.trim_end_matches('\n').to_owned() + "\n").chain(flow()).collect()
        }
        _ if name == DOCKERFILE => images(lines),
        _ if REQUIREMENTS_FILE.is_match(name) => {
            let option = |line: &String| Some(format!("pip:index {}", origin(&OPTION_ADDRESS.captures(line)?[1])));
            let mut found: BTreeSet<String> =
                lines.iter().filter_map(|line| address(line).or_else(|| option(line))).collect();
            // pip reads the options as a shell does. One that no plain line has is another item.
            for line in lines.iter().filter(|line| !line.starts_with('#') && !ADDRESS.is_match(line)) {
                let bare = uncommented(line).replace(['"', '\'', '\\'], "");
                for source in ANY_OPTION.captures_iter(&bare).map(|option| origin(&option[1])) {
                    if !found.contains(&format!("pip:index {source}")) {
                        found.insert(format!("pip:other index {source}{LATER}"));
                    }
                }
            }
            in_parts(lines, &mut found);
            found
        }
        _ => flow(),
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
        let direct = go_mod(&file.lines, go_words, required);
        let all = go_mod(&file.lines, go_words, |verb, args, _| required(verb, args, ""));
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
