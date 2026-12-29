//! Copies in the tests: lines that stand in two places in the same order, also with other names or a few other lines between.

use std::collections::{HashMap, HashSet};

use crate::{KEYWORDS, Tracked, WINDOW, budget::Budget, hash, logic_of};

/// How many distinct words a copy needs.
const WORDS: usize = 25;
/// A copy needs this many different lines, so rows of one form are not a copy.
const FORMS: usize = 5;
/// Where the next line of a copy can be: at most 3 lines away on each side, the nearest first.
const STEPS: [(usize, usize); 9] = [(1, 1), (1, 2), (2, 1), (1, 3), (2, 2), (3, 1), (2, 3), (3, 2), (3, 3)];
/// Each line is compared with this many later places that have the same line, so the work grows with the size only.
const NEAR: usize = 4;
/// Words that say nothing about where a line comes from.
const COMMON: [&str; 22] = [
    "None",
    "nil",
    "null",
    "undefined",
    "true",
    "false",
    "True",
    "False",
    "self",
    "this",
    "err",
    "error",
    "Error",
    "string",
    "str",
    "int",
    "bool",
    "is",
    "new",
    "ne",
    "eq",
    "exit",
];

/// The file, from 0, and the number of the line.
type Place = (usize, usize);

/// A line of logic. Its texts are hashes, because a large repository has very many.
struct Line {
    number: u32,
    text: u64,
    shape: u64,
    /// Where its words start in the file. They end where those of the next line start.
    words: u32,
}

pub(crate) struct File<'a> {
    pub source: &'a Tracked,
    lines: Vec<Line>,
    /// The hash of each word, or 0 for one that says nothing about where a line comes from.
    words: Vec<u64>,
}

/// More files or lines than this do not fit in one checkout.
fn small(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

impl<'a> File<'a> {
    pub fn of(source: &'a Tracked) -> Self {
        let (mut lines, mut words) = (Vec::new(), Vec::new());
        for row in logic_of(source) {
            let (text, shape) = (hash(row.text), hash(&row.shape));
            lines.push(Line { number: small(row.number), text, shape, words: small(words.len()) });
            words.extend(row.tokens.iter().map(|word| if says(word) { hash(word).max(1) } else { 0 }));
        }
        lines.shrink_to_fit();
        words.shrink_to_fit();
        Self { source, lines, words }
    }

    /// The bytes that it takes.
    pub fn size(&self) -> usize {
        32 * self.lines.len() + 8 * self.words.len() + 64
    }

    pub fn texts(&self) -> impl Iterator<Item = u64> {
        self.lines.iter().map(|line| line.text)
    }

    fn words(&self, line: usize) -> &[u64] {
        let end = self.lines.get(line + 1).map_or(self.words.len(), |next| next.words as usize);
        &self.words[self.lines[line].words as usize..end]
    }
}

/// Whether a word says something about the line.
fn says(word: &str) -> bool {
    word.len() > 1
        && word.starts_with(|c: char| c.is_ascii_alphabetic() || "_\"'".contains(c))
        && !KEYWORDS.contains(&word)
        && !COMMON.contains(&word)
}

/// Two lines that match, and what they share.
#[derive(Debug)]
pub(crate) struct Row {
    pub places: [Place; 2],
    pub texts: [u64; 2],
    form: u64,
    words: Box<[Word]>,
}

/// A hash of an equal word, which is even, or of two words, which is odd.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
struct Word(u64);

impl Word {
    fn of((x, y): (u64, u64)) -> Self {
        if x == y { Self(x & !1) } else { Self(hash((x, y)) | 1) }
    }

    fn is_renamed(self) -> bool {
        self.0 & 1 == 1
    }
}

/// Two places with the same lines.
pub(crate) type Copy = Vec<Row>;

/// Two lines of one shape.
type Pair = [(usize, usize); 2];

/// The pairs of words, in two lines of one shape, that say something about the line.
fn pairs(files: &[File], [a, b]: Pair) -> impl Iterator<Item = (u64, u64)> {
    let of = |at: (usize, usize)| files[at.0].words(at.1).iter().copied();
    of(a).zip(of(b)).filter(|(word, _)| *word != 0)
}

fn has_equal(files: &[File], pair: Pair) -> bool {
    pairs(files, pair).any(|(x, y)| x == y)
}

/// Whether the rows are a copy and not only lines of the same form.
pub(crate) fn is_copy(rows: &[&Row]) -> bool {
    let (mut equal, mut renamed) = (HashSet::new(), HashMap::<Word, usize>::new());
    for word in rows.iter().flat_map(|row| &row.words) {
        if word.is_renamed() {
            *renamed.entry(*word).or_default() += 1;
        } else {
            equal.insert(*word);
        }
    }
    // A name that was replaced twice in the same way is as good as an equal word.
    let words = equal.len() + renamed.values().filter(|uses| **uses > 1).count();
    let forms: HashSet<u64> = rows.iter().map(|row| row.form).collect();
    rows.len() >= WINDOW && words >= WORDS && forms.len() >= FORMS
}

fn row(files: &[File], pair: Pair) -> Row {
    let [a, b] = pair.map(|(file, line)| &files[file].lines[line]);
    Row {
        places: [(pair[0].0, a.number as usize), (pair[1].0, b.number as usize)],
        texts: [a.text, b.text],
        form: if a.text == b.text { a.text } else { a.shape },
        words: pairs(files, pair).map(Word::of).collect(),
    }
}

/// The matching lines from `start` on, with a few other lines between them.
fn follow(files: &[File], start: Pair) -> Vec<Pair> {
    let [(first, mut i), (second, mut j)] = start;
    let [a, b] = [&files[first].lines, &files[second].lines];
    let end = if first == second { j } else { a.len() };
    let mut chain = vec![start];
    let matches = |i: usize, j: usize, next: bool| {
        i < end && j < b.len() && a[i].shape == b[j].shape && (next || has_equal(files, [(first, i), (second, j)]))
    };
    while let Some((down, across)) = STEPS.iter().find(|step| matches(i + step.0, j + step.1, **step == (1, 1))) {
        (i, j) = (i + down, j + across);
        chain.push([(first, i), (second, j)]);
    }
    chain
}

/// Whether the chain has as many distinct pairs of words as a copy needs.
fn has_words(files: &[File], chain: &[Pair]) -> bool {
    let mut seen = HashSet::with_capacity(WORDS);
    chain.iter().flat_map(|pair| pairs(files, *pair)).any(|pair| seen.insert(pair) && seen.len() == WORDS)
}

/// The copies in `files`, or nothing when the budget ends.
pub(crate) fn find(files: &[File], budget: &Budget) -> Option<Vec<Copy>> {
    let lines: usize = files.iter().map(|file| file.lines.len()).sum();
    budget.work(700 * lines)?;
    budget.keep(48 * lines)?;
    // Each line by its text, by its shape and by the shapes from it on. In a large repository each line of a copy can be
    // common, but not all of them in a row.
    let mut places: Vec<(u64, u32, u32)> = Vec::with_capacity(3 * lines);
    for (file, found) in files.iter().enumerate() {
        for (number, line) in found.lines.iter().enumerate() {
            places.push((line.text, small(file), small(number)));
            places.push((hash(("shape", line.shape)), small(file), small(number)));
        }
        for (number, block) in found.lines.windows(WINDOW).enumerate() {
            let shapes: [u64; WINDOW] = std::array::from_fn(|at| block[at].shape);
            places.push((hash(shapes), small(file), small(number)));
        }
    }
    places.sort_unstable();
    let mut starts: Vec<[u32; 4]> = Vec::new();
    for (at, (key, file, line)) in places.iter().enumerate() {
        for (_, other, below) in places[at + 1..].iter().take(NEAR).take_while(|place| place.0 == *key) {
            let pair = [(*file as usize, *line as usize), (*other as usize, *below as usize)];
            if has_equal(files, pair) {
                starts.push([*file, *other, *line, *below]);
            }
        }
        if starts.len() == starts.capacity() {
            // The next line can need more room, and a vector doubles.
            budget.keep(16 * starts.len().max(1024))?;
            starts.reserve_exact(starts.len().max(1024));
        }
    }
    drop(places);
    budget.free(48 * lines);
    starts.sort_unstable();
    starts.dedup();
    // The lines of the chains so far between the same two files.
    let mut done: HashSet<(u32, u32)> = HashSet::new();
    let mut last = [0; 2];
    let mut copies = Vec::new();
    for start in starts {
        if last != start[..2] {
            budget.free(24 * done.len());
            (done, last) = (HashSet::new(), [start[0], start[1]]);
        }
        if done.contains(&(start[2], start[3])) {
            continue;
        }
        let [first, second, i, j] = start.map(|number| number as usize);
        let [a, b] = [&files[first].lines[..i], &files[second].lines[..j]];
        // A copy can begin with a few lines that have no equal word.
        let before = a.iter().rev().zip(b.iter().rev());
        let back = before.take(WINDOW).take_while(|(a, b)| a.shape == b.shape).count();
        let chain = follow(files, [(first, i - back), (second, j - back)]);
        let words: usize = chain.iter().map(|[(file, line), _]| files[*file].words(*line).len()).sum();
        budget.work(350 * chain.len() + 80 * words)?;
        let before = done.len();
        done.extend(chain.iter().map(|[a, b]| (small(a.1), small(b.1))));
        budget.keep(24 * (done.len() - before))?;
        if chain.len() < WINDOW || !has_words(files, &chain) {
            continue;
        }
        let mut rows: Vec<Row> = chain.into_iter().map(|pair| row(files, pair)).collect();
        // The lines around a copy can have the same shape by chance: then each of their words differs, and only there.
        let mut uses: HashMap<Word, usize> = HashMap::new();
        rows.iter().flat_map(|row| &row.words).for_each(|word| *uses.entry(*word).or_default() += 1);
        let alone = |word: &Word| word.is_renamed() && uses[word] == 1;
        let chance = |row: &Row| !row.words.is_empty() && row.words.iter().all(alone);
        rows.truncate(rows.iter().rposition(|row| !chance(row)).map_or(0, |last| last + 1));
        rows.drain(..rows.iter().take_while(|row| chance(row)).count());
        if is_copy(&rows.iter().collect::<Vec<_>>()) {
            budget.keep(96 * rows.len() + 8 * words)?;
            rows.shrink_to_fit();
            copies.push(rows);
        }
    }
    Some(copies)
}

/// The lines of the copies.
pub(crate) fn places<'a>(copies: impl Iterator<Item = &'a Copy>) -> HashSet<Place> {
    copies.flatten().flat_map(|row| row.places).collect()
}
