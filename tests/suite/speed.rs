//! No input may make the gate slow: each of these texts opens something very often and never closes it.

use std::time::{Duration, Instant};

use crate::common::{Repo, failing, keys, measured};

/// Twice the text may take twice the time and not four times. The limit has room for a slow machine.
fn is_fast(name: &str, unit: &str) {
    let text = unit.repeat(400_000 / unit.len());
    let start = Instant::now();
    measured(&[(name, &text)]);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "{unit:?} in {name}: {took:?}");
}

#[test]
fn comments_without_an_end() {
    is_fast("tests/a_test.js", "/* a( ");
}

#[test]
fn quotes_and_patterns_without_an_end() {
    is_fast("tests/a_test.js", "\\\"a ");
    is_fast("run.js", "\\'a ");
    is_fast("tests/b_test.js", "(/[ (/a/ ");
}

#[test]
fn brackets_without_an_end() {
    is_fast("a_test.go", "func (a( ");
}

#[test]
fn commands_without_an_end() {
    is_fast("a.sh", "npm i a; pip install b; ");
    is_fast("b.sh", "pip install b; ");
    is_fast("c.sh", "curl -o a b.c;chmod +x a;sh a;$(\"");
    is_fast("d.sh", "irm a iex ");
    is_fast("action.yml", "image: *a\n");
    is_fast(".github/workflows/a.yml", "on: x\njobs:\n  a:\n    container: *a\n    name: \"x\n   y\n");
}

#[test]
fn many_links_to_one_large_file() {
    let repo = Repo::new(&[("a.txt", &"a b\n".repeat(200_000))]);
    for number in 0..2000 {
        std::os::unix::fs::symlink("a.txt", repo.root.join(format!("{number}.txt"))).expect("the link is made");
    }
    repo.commit(&[], "links");
    let start = Instant::now();
    assert_eq!(keys(&repo.measure(), "unmeasured_files").len(), 2000);
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

#[test]
fn a_global_package_stands_in_its_own_command() {
    let found = |line: &str| keys(&measured(&[("a.sh", line)]), "unpinned_packages");
    assert_eq!(found("npm install --loglevel error -g prettier\n"), ["a.sh: prettier"]);
    assert_eq!(found("npm install a; npm install -g prettier\n"), ["a.sh: prettier"]);
    assert_eq!(found("npm install a | tee -g log\n"), [""; 0]);
    // Only the command that runs a package takes one name.
    assert_eq!(found("pip install a b && pipx run c d\n"), ["a.sh: a", "a.sh: b", "a.sh: c"]);
}

const LONG: &str = "a line too long to read";

#[test]
fn a_line_that_no_pattern_reads_counts() {
    let read = |name: &str, text: &str| {
        let found = measured(&[(name, text)]);
        (keys(&found, "unmeasured_files").len(), keys(&found, "unpinned_packages").len())
    };
    let end = "; pip install b\n";
    let line = |size: usize| format!("{}{end}", "a".repeat(size - end.len() + 1));
    assert_eq!(read("a.sh", &line(4095)), (0, 1));
    assert_eq!(read("a.sh", &line(4096)), (1, 0));
    // A command that goes on in the next lines is one text.
    let command = |count: usize| format!("run {}{end}", "aaaaaaaa \\\n".repeat(count));
    assert_eq!(read("a.sh", &command(450)), (0, 1));
    assert_eq!(read("a.sh", &command(460)), (1, 0));
    let job = |count: usize| {
        format!(
            "on: push\njobs:\n  a:\n    name: \"{}slop\\\n      gate\"\n    runs-on: x\n",
            "\\\n      ".repeat(count)
        )
    };
    let gate = |text: &str| keys(&measured(&[(".github/workflows/a.yml", text)]), "gate_workflow").len();
    assert_eq!(gate(&job(450)), 1);
    let name = format!("on: push\njobs:\n  a:\n    name: \"{}\"\n", "b\\\n      ".repeat(5000));
    assert_eq!(read(".github/workflows/a.yml", &name).0, 1);
}

#[test]
fn an_edit_of_a_line_that_is_too_long_counts_again() {
    let text = |end: &str| format!("x = 1\ny = \"{}{end}\"\n", "a".repeat(5000));
    let base = measured(&[("a.py", &text("b"))]);
    assert_eq!(keys(&base, "unmeasured_files"), [format!("a.py: {LONG}")]);
    assert_eq!(failing(&base, &measured(&[("a.py", &format!("z = 1\n{}", text("b")))])), [""; 0]);
    assert_eq!(failing(&base, &measured(&[("a.py", &text("c"))])), ["unmeasured_files"]);
}

/// `Pattern` refuses a text above 4 KiB, so an addition that takes each pattern from there and joins no lines on its own
/// cannot search a longer one.
#[test]
fn the_additions_search_only_pieces() {
    let source = |name: &str| std::fs::read_to_string(format!("{}/src/{name}.rs", env!("CARGO_MANIFEST_DIR")));
    // `starts_inside` goes through a file once for each kind of quote and has no pattern.
    for (name, joins) in [("more", 0), ("hollow", 0), ("unpinned", 0), ("words", 0), ("copies", 0), ("idle", 1)] {
        let text = source(name).expect("the source is there");
        assert!(!text.contains("\nre!(") && !text.contains("Regex"), "{name}");
        assert_eq!(text.matches(".join(").count() + text.matches(".concat()").count(), joins, "{name}");
    }
    // The floor reads whole lines with these. An addition hands them only lines that are short by then.
    let text = source("manifest").expect("the source is there");
    let names: Vec<&str> = text.split("\nre!(").skip(1).map(|rest| rest.trim_start()).collect();
    let floor = ["ACTION", "REQUIREMENT", "REQUIREMENTS_FILE", "INDIRECT", "SEPARATORS"];
    assert_eq!(names.iter().map(|rest| rest.split(',').next().unwrap_or_default()).collect::<Vec<_>>(), floor);
    let more = source("more").expect("the source is there");
    let (short, reads) = (more.find("*line = String::new()"), more.find("self.in_file("));
    assert!(short.is_some() && short < reads, "each line is short before anything is searched");
}

#[test]
fn lines_of_the_longest_piece() {
    for unit in [". <(curl eval `curl ` ", "npm i a npx -y b ", "${{'${{}}'", "t.Skip(\"", "{\"a\\\\\"uses", ",image:&"]
    {
        for name in ["a.sh", ".github/workflows/a.yml", "tests/test_a.py", "go.mod"] {
            let line = format!("    name: {}\n", unit.repeat(4080 / unit.len()));
            is_fast(name, &line);
        }
    }
}

#[test]
fn a_piece_ends_before_the_line_that_does_not_fit() {
    // The long line has 4,095 bytes with its end, and each empty line after it has one more.
    let filler = "a".repeat(4095 - "\tx()\n".len());
    let helper = format!("func helper() {{\n\tx({filler})\n\n\n\n}}\n");
    let text = format!("package a\n\n{helper}\nfunc TestA(t *testing.T) {{\n\thelper()\n}}\n");
    assert_eq!(keys(&measured(&[("a_test.go", &text)]), "unmeasured_files").len(), 0);
}
