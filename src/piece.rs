//! The one way in which the additions search a text: a pattern that takes at most `LIMIT` bytes. What they search is a line,
//! or lines that `pieces` joins, and a longer line is an item of its own. So the work of a pattern grows with the size of a
//! file and never with its square.

use std::borrow::Cow;

use regex::{Captures, Match, Regex};

/// The bytes of a piece. A line needs one less, because it ends in the piece.
pub(crate) const LIMIT: usize = 4096;

/// What a line costs at most: a pattern that finds many short things can read the rest of the line again for each.
///
/// A head of 20 MB in lines of 4 KiB costs 20e6 * (45 + 4096 * 3 / 10) < 26e9, which is 26 seconds, and `budget::WORK` ends
/// each search at 45 seconds whatever is in the files.
pub(crate) fn cost(line: usize) -> usize {
    200 + 45 * line + 3 * line * line / 10
}

/// A pattern that refuses a longer text.
pub(crate) struct Pattern(Regex);

fn checked(text: &str) -> &str {
    assert!(text.len() <= LIMIT, "a pattern gets a text of {} bytes", text.len());
    text
}

impl Pattern {
    pub fn new(pattern: &str) -> Self {
        Self(Regex::new(pattern).expect("the pattern is valid"))
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.0.is_match(checked(text))
    }

    pub fn find<'t>(&self, text: &'t str) -> Option<Match<'t>> {
        self.0.find(checked(text))
    }

    pub fn find_iter<'t>(&self, text: &'t str) -> impl Iterator<Item = Match<'t>> {
        self.0.find_iter(checked(text))
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.0.captures(checked(text))
    }

    pub fn captures_iter<'t>(&self, text: &'t str) -> impl Iterator<Item = Captures<'t>> {
        self.0.captures_iter(checked(text))
    }

    pub fn replace_all<'t>(&self, text: &'t str, by: impl regex::Replacer) -> Cow<'t, str> {
        self.0.replace_all(checked(text), by)
    }

    pub fn split<'t>(&self, text: &'t str) -> impl Iterator<Item = &'t str> {
        self.0.split(checked(text))
    }
}

/// Add a line to the last piece, or start another one when it does not fit.
pub(crate) fn push(pieces: &mut Vec<String>, line: &str) {
    if pieces.last().is_none_or(|last| last.len() + line.len() >= LIMIT) {
        pieces.push(String::new());
    }
    let last = pieces.last_mut().expect("one is there");
    last.push_str(line);
    last.push('\n');
}

/// The lines, joined as far as they fit.
pub(crate) fn pieces<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut found = Vec::new();
    lines.into_iter().for_each(|line| push(&mut found, line));
    found
}
