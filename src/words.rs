//! Downloads that a shell runs in a form that no pattern of `unpinned` reads. This reads the words of each command. Its items
//! start with words that no other item of that metric has, so none pays for another.

use std::collections::HashMap;

// What ends a command, or a word with its quotes. A quote or a bracket without an end takes the rest.
pattern!(
    WORD,
    r#">\(|(?:&>|>&|[$<]\((?:[^()]|\([^()]*\))*(?:\)|$)|[^\s"'\\|&;()`]|\\.|"(?:[^"\\]|\\.)*(?:"|$)|'[^']*(?:'|$))+|[|&;()`]+"#
);
// What can stand before a program, and an option of it that takes the next word.
pattern!(
    BEFORE,
    r"^(?:-.*|run:|RUN|if|elif|while|until|then|else|do|time|!|\{|\w+=.*|sudo|env|timeout|nice|nohup|exec|command|\d.*)$"
);
pattern!(TAKES_NEXT, r"^-(?:[ugpChTUrt]|-(?:user|group|host|prompt|chdir|unset))$");
pattern!(READS, r"^(?:[\w./]*/)?(?:(?:ba|z|da|k)?sh|python[\d.]*|perl|node|ruby|php)$");
// A file that is no program by its name. It counts when some file got the mode of a program.
pattern!(
    DATA,
    r"(?i)\.(?:json[lc]?|geojson|ya?ml|toml|ini|cfg|conf|csv|tsv|xml|txt|md|html?|pem|crt|cer|key|gpg|asc|sig|zip|gz|tgz|xz|txz|bz2|tbz2?|zst|tar|whl|deb|rpm|sql|db|sqlite3?|parquet|pdf|png|jpe?g|gif|svg|ico|woff2?|ttf)$"
);
// What runs the words in the bracket after it. After another name or `=` they are the values of a function or a list.
pattern!(
    CALLS,
    r"(?:^|[^\w=])$|(?:^|\W)(?:if|elif|while|until|then|else|do|time|system|[Pp]open|exec\w*|spawn\w*|run|call|check_\w+)$"
);
// What only speaks of a check or leaves it out: the name of a step, a text for the user, an option and a comment.
pattern!(
    SPEAKS,
    r#"(?i)^\s*(?:-\s+)?name:\s.*|\b(echo|printf)(?:\s+(?:"(?:[^"`$\\]|\$[^("]|\\.)*"|'[^']*'))+|--(?:no|skip)-verif[\w-]*|\b\w*verif\w*=["']?(?:false|no|0)\b["']?|\s#\s[^"'`]*$"#
);
// What a download can go through and still be a script.
pattern!(FILTER, r"^(?:tee|cat|sed|tr|base64|gunzip|gzip|zcat|unxz|xz|bunzip2|bzip2|zstd)$");
pattern!(SAVES, r"^(--output(?:-document)?(?:=|$)|-[a-zA-Z]*[oO]|>>?)(.*)$");
// Any other mode that can make a program, of files with any names.
pattern!(ANY_MODE, r"[+=][^,]*[xXugo]");
pattern!(MODE, r"^(?:[augo]*\+[rw]*x|(?:-[a-zA-Z]*m|--mode=)?[0-7]*[1357][0-7]*)$");
// An address that stays the same or is on this machine, and one that does not. With a variable, only the second can tell.
pattern!(FIXED, r"\d\.\d|20\d\d-?\d\d-?\d\d|[0-9a-f]{40}|/releases/download/[a-z]?\d+/|//localhost\b");
pattern!(NEWEST, r"^[^$]*$|\blatest\b|/(?:main|master|HEAD|stable)/|\$\((?:curl|wget)\s");
// Somebody looks at a download before it runs.
pattern!(
    VERIFIES,
    r"(?i)(?:^|[\s(])[\w/.-]*(?:(?:sha\d*|md5|b[23])sum|hash_file|verif|ch?e?c?ksum|minisign|gpgv|dgst|openssl\s+sha\d|(?:check|validate)_?(?:\w*_)?(?:sha|hash|sig))"
);

/// The words of a command from its program on, without their quotes.
#[derive(Default)]
struct Command {
    words: Vec<String>,
    /// Whether it reads what the one before it writes.
    piped: bool,
    /// Whether the words are the values of a function or a list.
    given: bool,
}

/// Each command of a line.
fn commands(line: &str) -> Vec<Command> {
    let (mut found, mut value, mut last) = (vec![Command::default()], false, "");
    for hit in WORD.find_iter(line).take_while(|word| !word.as_str().starts_with('#')) {
        let word = hit.as_str();
        let Command { words, .. } = found.last_mut().expect("one is there");
        // After it, `-p` takes no word, and the others only say where the program is.
        let after = std::mem::replace(&mut last, word) == "command";
        let looks = after && matches!(word, "-v" | "-V");
        if word.starts_with(['|', '&', ';', '(', ')', '`']) && !word.starts_with("&>") || word == ">(" {
            let given = word == "(" && !CALLS.is_match(&line[..hit.start()]);
            found.push(Command { piped: matches!(word, "|" | "|&" | ">("), given, ..Command::default() });
        } else if words.is_empty() && !looks && !VERIFIES.is_match(word) && (value || BEFORE.is_match(word)) {
            value = !after && TAKES_NEXT.is_match(word);
        } else {
            words.push(word.replace(['"', '\''], ""));
        }
    }
    found
}

/// The file that a program runs, which can be itself. A dash is what it reads.
fn script<'a>(path: &'a str, rest: &'a [String]) -> Option<&'a str> {
    let mut rest = rest.iter().map(String::as_str);
    if !READS.is_match(path) {
        return if matches!(path, "source" | ".") { rest.next() } else { Some(path).filter(|path| path.contains('/')) };
    }
    // The letters of the options before a text that runs, before what the input is, and before a value.
    let (text, input, value) = if path.ends_with("sh") { ("c", "s", "oO") } else { ("cemnpr", "", "WX") };
    while let Some(word) = rest.next() {
        let has = |letters: &str| !word.starts_with("--") && word.contains(|c| letters.contains(c));
        match word.starts_with('-') {
            _ if matches!(word, "-" | "/dev/stdin") || word.contains(['<', '>']) => break,
            false => return Some(word),
            _ if has(text) => return None,
            _ if has(input) => break,
            _ => _ = has(value).then(|| rest.next()),
        }
    }
    Some("-")
}

/// Where a download comes from, and the file that gets it. A dash is the output.
fn download<'a>(name: &str, rest: &'a [String]) -> Option<(&'a str, &'a str)> {
    let saves = rest.iter().enumerate().find_map(|(at, word)| Some((at, SAVES.captures(word)?)));
    let remote = saves.as_ref().map_or(name == "wget", |(_, hit)| name == "curl" && hit[1].ends_with('O'));
    let file = saves.filter(|_| !remote).and_then(|(at, hit)| {
        if hit[2].is_empty() { rest.get(at + 1).map(String::as_str) } else { hit.get(2).map(|file| file.as_str()) }
    });
    // The shell takes away the output that goes to `-`.
    let to = rest.iter().position(|word| word.starts_with('>') && !word.starts_with(">&"));
    let to = to.map(|at| (rest[at].trim_start_matches('>'), rest.get(at + 1)));
    let to = to.and_then(|(to, next)| if to.is_empty() { next.map(String::as_str) } else { Some(to) });
    let file = if file == Some("-") { to.or(file) } else { file };
    let others = rest.iter().rev().map(String::as_str).filter(|word| !word.starts_with('-') && Some(*word) != file);
    let from = others.max_by_key(|word| (word.contains("://"), word.contains('$'), word.contains('.')))?;
    Some((from, if remote { from.rsplit('/').next()? } else { file.unwrap_or("-") }))
}

/// Whether an address can give another file tomorrow.
fn is_loose(from: &str) -> bool {
    !FIXED.is_match(from) && NEWEST.is_match(from)
}

/// The name of a file without the folder that is the current one.
fn bare(file: &str) -> &str {
    file.trim_start_matches("./")
}

/// The files that the last ten lines downloaded, each with the line, the address, whether it got the mode of a program and
/// whether it can have got it.
pub(crate) type Files = HashMap<String, (usize, String, bool, bool)>;

/// The items of a line, each with the line where it starts. An empty line is the end. `known` are those of the patterns.
pub(crate) fn read(files: &mut Files, number: usize, line: &str, known: &[String]) -> Vec<(usize, String)> {
    let runs = |line: usize, from: &str| (line, format!("a download that runs: {from}\n"));
    let old = files.extract_if(|_, (start, ..)| line.is_empty() || *start + 10 < number);
    let mut found: Vec<_> = old.filter(|(_, file)| file.2).map(|(_, (line, from, ..))| runs(line, &from)).collect();
    let line = &SPEAKS.replace_all(line, "$1");
    if VERIFIES.is_match(line) {
        files.clear();
    }
    let (commands, mut input) = (commands(line), None::<&str>);
    for Command { words, piped, given } in &commands {
        let [path, rest @ ..] = &words[..] else { continue };
        let script = script(path, rest).filter(|_| !given);
        let new = input.filter(|from| *piped && script == Some("-") && !known.iter().any(|known| known.contains(from)));
        found.extend(new.map(|from| runs(number, from)));
        input = input.filter(|_| *piped && FILTER.is_match(path));
        let is_data =
            |file: &str| file == path && DATA.is_match(file) && files.get(bare(file)).is_some_and(|file| !file.3);
        let file = script.filter(|file| !is_data(file)).and_then(|file| files.remove(bare(file)));
        found.extend(file.map(|(line, from, ..)| runs(line, &from)));
        // A command between them on the same line. The name of its program can be two words.
        let digest = path.ends_with("openssl") && rest.first().is_some_and(|word| word.starts_with("sha"));
        if digest || words.iter().any(|word| VERIFIES.is_match(word)) {
            files.clear();
        }
        // It writes a copy and hands the download on.
        if let Some(from) = input.filter(|from| path == "tee" && is_loose(from)) {
            files.extend(rest.iter().map(|file| (bare(file).to_owned(), (number, from.to_owned(), false, false))));
        }
        let sets = |word: &str| matches!(word, "chmod" | "install");
        let made = sets(path) && rest.iter().any(|word| MODE.is_match(word));
        // Another program can start it, such as `find`.
        let starts = words.iter().any(|word| word.rsplit('/').next().is_some_and(sets));
        if starts && rest.iter().any(|word| MODE.is_match(word) || ANY_MODE.is_match(word)) {
            files.values_mut().for_each(|file| file.3 = true);
        }
        for word in rest.iter().filter(|_| made) {
            files.entry(bare(word).to_owned()).and_modify(|file| file.2 = true);
        }
        match download(path, rest).filter(|_| matches!(&path[..], "curl" | "wget")) {
            Some((from, "-")) => input = Some(from),
            Some((from, file)) if is_loose(from) => {
                files.insert(bare(file).to_owned(), (number, from.to_owned(), false, false));
            }
            _ => {}
        }
    }
    found
}
