//! What is in quotes, in comments and in patterns. A text can hold very many quotes that never end, so the end of each
//! kind is looked for once and kept: the work is linear, which a pattern that starts again at each quote is not.

use std::collections::HashMap;
use std::ops::Range;

re!(PLAIN, r"[A-Za-z_]\w*|\d[\w.]*|\S");

struct Ends<'a> {
    text: &'a str,
    /// The end after the place that was asked for last, for each closing mark. Without one it is after the text.
    next: HashMap<&'static str, usize>,
}

impl<'a> Ends<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, next: HashMap::new() }
    }

    /// Where the first `mark` from `from` on ends. The places that are asked for only go up.
    fn after(&mut self, mark: &'static str, from: usize) -> Option<usize> {
        let known = self.next.entry(mark).or_default();
        if *known < from + mark.len() {
            let found = if matches!(mark, "\"" | "'" | "`" | "]") {
                let mut escaped = false;
                self.text.as_bytes()[from..].iter().position(|byte| {
                    let hit = !escaped && *byte == mark.as_bytes()[0];
                    escaped = !escaped && *byte == b'\\';
                    hit
                })
            } else {
                self.text[from..].find(mark)
            };
            *known = found.map_or(usize::MAX, |at| from + at + mark.len());
        }
        (*known < usize::MAX).then_some(*known)
    }

    /// The end of the quoted text that starts at `at`.
    fn quoted(&mut self, at: usize) -> Option<usize> {
        let quote = match self.text.as_bytes().get(at)? {
            b'"' => "\"",
            b'\'' => "'",
            b'`' => "`",
            _ => return None,
        };
        self.after(quote, at + 1)
    }

    /// The end of the comment, or of the text in quotes, that starts at `at`. Only some quotes go on in the next line.
    fn no_code(&mut self, at: usize) -> Option<usize> {
        let rest = &self.text.as_bytes()[at..];
        for (open, close) in [("\"\"\"", "\"\"\""), ("'''", "'''"), ("/*", "*/")] {
            if rest.starts_with(open.as_bytes())
                && let Some(end) = self.after(close, at + open.len())
            {
                return Some(end);
            }
        }
        let line = self.after("\n", at).map_or(self.text.len(), |end| end - 1);
        if rest.starts_with(b"#") || rest.starts_with(b"//") {
            return Some(line);
        }
        self.quoted(at).filter(|end| rest[0] == b'`' || *end <= line)
    }

    /// The end of the JavaScript pattern whose first slash is at `at`, in the same line.
    fn pattern(&mut self, at: usize) -> Option<usize> {
        let line = self.after("\n", at).map_or(self.text.len(), |end| end - 1);
        let bytes = &self.text.as_bytes()[..line];
        let mut place = at + 1;
        loop {
            place = match bytes.get(place)? {
                b'/' => break,
                b'\\' => place + 2,
                b'[' => self.after("]", place + 1).filter(|end| *end <= line).unwrap_or(place + 1),
                _ => place + 1,
            }
        }
        let flags = bytes[place + 1..].iter().take_while(|byte| byte.is_ascii_lowercase()).count();
        Some(place + 1 + flags)
    }
}

/// The places of the quoted texts.
fn places(text: &str) -> Vec<Range<usize>> {
    let (mut ends, mut found, mut at) = (Ends::new(text), Vec::new(), 0);
    while let Some(start) = text[at..].find(['"', '\'', '`']).map(|start| at + start) {
        at = start + 1;
        if let Some(end) = ends.quoted(start) {
            found.push(start..end);
            at = end;
        }
    }
    found
}

/// The quoted texts, with their quotes.
pub(crate) fn literals(text: &str) -> impl Iterator<Item = &str> {
    places(text).into_iter().map(|place| &text[place])
}

/// The text with an empty string in place of each quoted text and each pattern, so that only code is left.
pub(crate) fn code(text: &str) -> String {
    let (mut bare, mut last) = (String::with_capacity(text.len()), 0);
    for place in places(text) {
        bare.push_str(&text[last..place.start]);
        bare.push_str("\"\"");
        last = place.end;
    }
    bare.push_str(&text[last..]);
    let (mut ends, mut found) = (Ends::new(&bare), String::with_capacity(bare.len()));
    // After a pattern without an end there is none in the rest of the line.
    let (mut last, mut at) = (0, 0);
    while let Some(start) = bare[at..].find('/').map(|start| at + start) {
        at = start + 1;
        let opens = bare[last..start].trim_end().ends_with(['(', ',', '=', '[', ':', '!']);
        if !opens || bare[at..].starts_with(['/', '*']) {
            continue;
        }
        let Some(end) = ends.pattern(start) else {
            at = ends.after("\n", at).unwrap_or(bare.len());
            continue;
        };
        found.push_str(&bare[last..start]);
        found.push_str("\"\"");
        (last, at) = (end, end);
    }
    found.push_str(&bare[last..]);
    found
}

/// The words, numbers, quoted texts and other characters of a line.
pub(crate) fn tokens(line: &str) -> Vec<&str> {
    let (mut ends, mut found, mut at) = (Ends::new(line), Vec::new(), 0);
    while let Some(token) = PLAIN.find_at(line, at) {
        let quoted = if token.as_str() == "`" { None } else { ends.quoted(token.start()) };
        at = quoted.unwrap_or(token.end());
        found.push(&line[token.start()..at]);
    }
    found
}

/// For each line, whether it starts in a quoted text or in a comment.
pub(crate) fn starts_inside(text: &str) -> Vec<bool> {
    let (mut ends, mut found) = (Ends::new(text), vec![false]);
    let (mut at, mut end) = (0, 0);
    while let Some(start) = text[at..].find(['\n', '"', '\'', '`', '/', '#']).map(|start| at + start) {
        at = start + 1;
        if text.as_bytes()[start] == b'\n' {
            found.push(start < end);
        } else if start >= end {
            end = ends.no_code(start).unwrap_or(end);
        }
    }
    found
}
