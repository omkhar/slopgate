//! Code that does nothing: a branch that changes nothing, and an error that is dropped.

use crate::{Item, Tracked, quotes};

pattern!(BRANCH, r"^(?:\}\s*)?(?:else\s+)?(?:if|elif)\b");
pattern!(ELSE, r"^(?:\}\s*)?else\s*[:{]$");
pattern!(JUMP, r"^(?:return|raise|throw|break|continue)\b");
pattern!(CATCHES_ALL, r"^except(?:\s+\(?(?:Exception|BaseException)\)?(?:\s+as\s+\w+)?)?\s*:$");
pattern!(EMPTY_CATCH, r"\bcatch\s*(?:\([^)]*\)\s*)?\{(\s*\})?$");

struct Row<'a> {
    number: usize,
    indent: usize,
    text: &'a str,
}

/// The lines of `file` that do nothing.
pub(crate) fn find(file: &Tracked) -> Vec<Item> {
    let text = file.lines.join("\n");
    let inside = quotes::starts_inside(&text);
    let all: Vec<Row> = file
        .lines
        .iter()
        .enumerate()
        .filter(|(number, line)| !inside[*number] && !line.trim().is_empty())
        .map(|(number, line)| Row { number, indent: line.len() - line.trim_start().len(), text: line.trim() })
        .collect();
    let mut found = Vec::new();
    let mut add =
        |row: &Row, why: &str| found.push(Item::at(&file.name, row.number + 1, &format!("{why}: {}", row.text)));
    let comment = |row: &Row| {
        row.text.starts_with("//")
            || row.text.starts_with("/*")
            || (row.text.starts_with('#') && !row.text.starts_with("#["))
    };

    // A reason in a comment keeps the error in sight.
    for (at, row) in all.iter().enumerate().filter(|(_, row)| !comment(row)) {
        let next = all.get(at + 1).map_or("", |row| row.text);
        let caught = EMPTY_CATCH.captures(row.text).is_some_and(|hit| hit.get(1).is_some() || next.starts_with('}'));
        if caught
            || (CATCHES_ALL.is_match(row.text) && matches!(next, "pass" | "..."))
            || (row.text.ends_with("err != nil {") && next == "}")
        {
            add(row, "drops the error");
        }
    }

    let code: Vec<Row> = all.into_iter().filter(|row| !comment(row)).collect();
    for (at, row) in code.iter().enumerate() {
        let rest = &code[at..];
        let after = |number: usize| rest.get(number).map_or(("", 0), |row| (row.text, row.indent));
        let (body, inner) = after(1);
        if !BRANCH.is_match(row.text) {
            continue;
        }
        let closed = usize::from(after(2).0 == "}");
        let (next, column) = after(2 + closed);
        let same = inner > row.indent && JUMP.is_match(body) && next == body && column == row.indent;
        let both =
            inner > row.indent && ELSE.is_match(after(2).0) && after(3) == (body, inner) && after(4).1 <= row.indent;
        let line = JUMP.is_match(body)
            && inner == row.indent
            && row.text.strip_suffix(body).is_some_and(|head| head.ends_with([' ', ')']));
        if same || both || line {
            add(row, "changes nothing");
        }
    }
    found
}
