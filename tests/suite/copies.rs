use slopgate::{Tools, measure_within};

use crate::common::{Files, Repo, failing, keys, measured};

/// The number of copied lines in files with these texts.
fn copied(files: Files) -> usize {
    measured(files).keys("duplicate_lines").len()
}

/// The metrics that stop a change from the first files to the second.
fn stops(before: Files, after: Files) -> Vec<&'static str> {
    let repo = Repo::new(before);
    let base = repo.measure();
    repo.commit(after, "change");
    failing(&base, &repo.measure())
}

const NOTHING: [&str; 0] = [];
const COPY: [&str; 1] = ["duplicate_lines"];

/// A test with a long setup.
fn setup(name: &str, last: &str) -> String {
    let body = "    folder = make_folder(prefix=\"readings\")\n    readings = folder / \"readings.jsonl\"\n    readings.write_text(encode(values), encoding=\"utf-8\")\n    state = folder / \"state.json\"\n    state.write_text(dump(phase=\"observe\", since=\"today\", history=empty))\n    settings = folder / \"settings.env\"\n    settings.write_text(\"LIMIT=40\")\n    report = collect(readings, state=state, settings=settings)\n";
    format!("def test_{name}(make_folder):\n{body}    assert report[\"{name}\"] == {last}\n\n")
}

#[test]
fn a_long_block_that_is_copied_between_tests_counts() {
    let app = ("app.py", "x = 1\n");
    let (one, two) = (setup("average", "2"), setup("count", "3"));
    let both = format!("{one}{two}");
    for name in ["tests/test_a.py", "a_test.go", "tests/run.sh"] {
        assert_eq!(stops(&[app], &[(name, &both)]), COPY, "{name}");
    }
    assert_eq!(stops(&[app, ("tests/test_a.py", &one)], &[("tests/test_b.py", &two)]), COPY);
    for name in ["testdata/a.py", "tests/fixtures/a.py", "tests/a.txt"] {
        assert_eq!(stops(&[app], &[(name, &both)]), NOTHING, "{name}");
    }
    assert_eq!(copied(&[("app.py", &one), ("tests/test_a.py", &two)]), 0, "code is not compared with tests");
    let body = "    answer = client.request(page.address)\n    if answer.status == 429:\n        client.wait(answer.delay)\n    rows = answer.decode(page.charset)\n    page.store(rows)\n";
    let short = format!("def test_a():\n{body}    assert 1\ndef test_b():\n{body}    assert 2\n");
    assert_eq!(copied(&[("tests/test_a.py", &short)]), 0, "a short block can repeat in tests");
    // The third test follows what the tests did before.
    let more = format!("{both}{}", setup("spread", "4"));
    assert!(copied(&[("tests/test_a.py", &more)]) > copied(&[("tests/test_a.py", &both)]));
    assert_eq!(stops(&[app, ("tests/test_a.py", &both)], &[("tests/test_a.py", &more)]), NOTHING);
}

#[test]
fn a_copy_in_the_tests_can_have_other_names_and_lines_between() {
    let one = setup("average", "2");
    let of = |two: &str| copied(&[("tests/a.py", &one), ("tests/b.py", two)]);
    assert_eq!(of(&one), 2 * 10);
    // The lines at the ends count when one of their words is equal or was replaced elsewhere in the same way.
    let renamed = one.replace("readings", "samples").replace("report", "result");
    assert_eq!(of(&renamed), 2 * 10);
    let spread = |gap: &str| renamed.replace("\n    ", &format!("\n{gap}    "));
    assert_eq!(of(&spread("    trace(1)\n    trace(2)\n")), 2 * 10);
    assert_eq!(of(&spread("    trace(1)\n    trace(2)\n    trace(3)\n")), 0, "too many lines between");
    let few: String = one.lines().take(6).map(|line| format!("{line}\n")).collect();
    assert_eq!(of(&few), 0, "too few words");
    let rows =
        |name: &str| (0..9).map(|n| format!("{name}(\"a{n}\", \"b{n}\", \"c{n}\", \"d{n}\")\n")).collect::<String>();
    assert_eq!(copied(&[("tests/a.py", &rows("check")), ("tests/b.py", &rows("value"))]), 0, "rows of one form");
}

#[test]
fn an_old_copy_that_moves_is_not_new() {
    let (one, two) = (setup("average", "2"), setup("count", "3"));
    let repo = Repo::new(&[("tests/a.py", &one), ("tests/b.py", &two)]);
    let base = repo.measure();
    repo.git(&["mv", "tests/b.py", "tests/c.py"]);
    assert_eq!(failing(&base, &repo.measure()), NOTHING);
    // Text that goes elsewhere pays for nothing.
    let other = |text: &str| {
        text.replace("readings", "samples")
            .replace("state", "phase")
            .replace("settings", "limits")
            .replace("folder", "place")
            .replace("report", "result")
    };
    let both = format!("{}{}", other(&one), other(&two));
    repo.commit(&[("tests/b.py", "x = 1\n"), ("tests/a.py", "x = 1\n"), ("tests/c.py", &both)], "swap");
    assert_eq!(failing(&base, &repo.measure()), COPY);
}

/// Files whose lines all have one form, each time in another order, so that each line matches each other.
fn alike(files: usize) -> Vec<(String, String)> {
    let text = |step: usize| (0..260).map(|n| format!("ab.x{}(ab)\n", n * step % 263)).collect::<String>();
    (0..files).map(|n| (format!("tests/many{n}.py"), text(2 * n + 3))).collect()
}

#[test]
fn a_search_that_is_too_long_needs_a_decision_and_the_floor_still_counts() {
    let app: String = (0..6).map(|n| format!("step_{n}(total)\n")).collect();
    let texts = alike(5);
    let many: Vec<(&str, &str)> = texts.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let too_much = "the whole checkout: too much to read".to_owned();
    let repo = Repo::new(&[("a.py", &app)]);
    let base = repo.measure();
    repo.commit(&many, "change");
    assert_eq!(failing(&base, &repo.measure()), NOTHING, "within the budget");
    for (work, kept) in [(40_000_000, usize::MAX), (usize::MAX, 400_000)] {
        let within = || measure_within(&repo.root, &Tools::default(), work, kept).expect("git works");
        let first = within();
        assert_eq!(failing(&base, &first), ["unmeasured_files"]);
        assert_eq!(keys(&first, "unmeasured_files"), std::slice::from_ref(&too_much), "one item");
        assert_eq!(failing(&first, &within()), NOTHING);
        // Nobody has seen what an edit adds.
        repo.commit(&[("tests/many0.py", "a = 1\n")], "an edit");
        assert_eq!(failing(&first, &within()), ["unmeasured_files", "gate_workflow"]);
        repo.commit(&[("b.py", &app)], "a copy in the code");
        assert!(failing(&base, &within()).contains(&"duplicate_lines"));
        repo.git(&["rm", "-q", "b.py"]);
        repo.commit(&many, "back");
    }
}

#[test]
fn nothing_of_the_second_list_runs_without_a_budget() {
    let late = ".github/tests/a.bin";
    let repo = Repo::new(&[("a.py", "x = 1  # noqa\n"), (late, "x\n"), (".gitattributes", "*.bin ident\n")]);
    let within = |work, kept| measure_within(&repo.root, &Tools::default(), work, kept);
    let full = repo.measure();
    let none = within(0, 0).expect("git works");
    assert_eq!(none.items, full.items, "the floor needs none");
    assert_eq!(none.more.values().map(Vec::len).sum::<usize>(), 1, "{:?}", none.more);
    // What git cannot give fails the run only when somebody asks for it.
    repo.git(&["update-index", "--cacheinfo", &format!("100644,{},{late}", "1".repeat(40))]);
    assert!(within(usize::MAX, usize::MAX).is_err());
    assert!(within(0, 0).is_ok());
}

#[test]
fn a_change_of_any_entry_needs_a_decision_when_the_budget_is_spent() {
    let (action, workflow) = (".github/actions/slopgate/action.yml", ".github/workflows/a.yml");
    let changes =
        [("120000", "l.py"), ("160000", "lib"), ("100755", action), ("100644", workflow), ("100644", ".github/a.bin")];
    for (mode, name) in changes {
        for (work, kept) in [(0, 0), (0, usize::MAX), (usize::MAX, 0)] {
            let repo = Repo::new(&[("a.py", "x = 1\n"), (action, "name: a\n"), (workflow, "on: push\n")]);
            let within = || measure_within(&repo.root, &Tools::default(), work, kept).expect("git works");
            let base = within();
            assert_eq!(failing(&base, &within()), NOTHING);
            repo.git(&["update-index", "--add", "--cacheinfo", &format!("{mode},{},{name}", "1".repeat(40))]);
            assert!(failing(&base, &within()).contains(&"unmeasured_files"), "{mode} {name} {work} {kept}");
        }
    }
}

#[test]
fn an_item_of_the_second_list_names_its_line() {
    let text = format!("{}{}", setup("average", "2"), setup("count", "3"));
    let found = measured(&[("tests/test_a.py", &text), ("b.py", "x = 1\ny = 2  # lgtm[x]\n")]);
    let copies = &found.more["duplicate_lines"];
    assert!(!copies.is_empty());
    for item in copies {
        let line = text.lines().nth(item.line - 1).expect("the line is there").trim();
        assert_eq!(item.key, format!("tests/test_a.py: {line}"));
    }
    assert_eq!(found.more["security_suppressions"][0].line, 2);
    assert!(found.more["security_suppressions"][0].text().ends_with("b.py: y = 2  # lgtm[x]"));
    let long = format!("x = 1\ny = \"{}\"\n", "a".repeat(5000));
    let settings = "[project]\nname = \"a\"\n[\"to\\u006fl\".ruff]\nselect = []\n";
    let found = measured(&[("a.py", &long), ("pyproject.toml", settings)]);
    let line = |metric: &str| found.more[metric].iter().map(|item| item.line).collect::<Vec<_>>();
    assert_eq!(line("unmeasured_files"), [2]);
    assert_eq!(line("lint_config"), [3, 4]);
}

#[test]
fn a_name_that_was_replaced_once_is_no_equal_word() {
    let of = |name: &str| {
        format!(
            "north = {name}aa(south, {name}ab)\neast[{name}ba] = west + {name}bb\nif river < {name}ca: lake({name}cb)\n\
             stone.{name}da(cloud).{name}db()\n{name}ea.wind(rain={name}eb, snow=[])\nfor leaf in {name}fa: root -= {name}fb\n\
             {{{name}ga: moss, {name}gb: fern}}\nclay @ {name}ha, sand % {name}hb\n"
        )
    };
    let found = |one: &str, two: &str| copied(&[("tests/a.py", one), ("tests/b.py", two)]);
    let rest = "harbor.bridge(valley, meadow)\n";
    let once = |name: &str| format!("{rest}{}", of(name));
    assert_eq!(found(&once("xx"), &once("yy")), 0, "20 equal words and 16 other ones");
    assert_eq!(found(&once("xx"), &once("xx")), 2 * 9, "36 equal words");
    // Each name again: now each was replaced twice in the same way.
    let twice = |name: &str| {
        let again = ["a+", "b-", "c*", "d/", "e|", "f&", "g^", "h%"];
        let line = |(at, sign): (&str, &str)| format!("{name}{at}a {sign} {name}{at}b\n");
        format!("{}{}", of(name), again.map(|pair| line(pair.split_at(1))).concat())
    };
    assert_eq!(found(&twice("xx"), &twice("yy")), 2 * 16);
}

#[test]
fn a_mark_in_both_texts_of_a_file_counts_once() {
    // The checkout holds another text than the commit, so the first list has the mark of `a.py` two times.
    let files = [(".gitattributes", "a.py ident\n"), ("a.py", "# $Id$\nx = 1  # noqa\n"), ("b.py", "y = 1  # noqa\n")];
    let repo = Repo::new(&files);
    repo.git(&["rm", "-q", "-r", "--cached", "."]);
    repo.git(&["reset", "-q", "--hard"]);
    let base = repo.measure();
    assert_eq!(base.items["suppressions"].len(), 3);
    repo.commit(&[(".gitattributes", "# none\n")], "one text");
    let head = repo.measure();
    assert_eq!(head.items["suppressions"].len(), 2);
    assert_eq!(failing(&base, &head), NOTHING);
    repo.commit(&[("c.py", "z = 1  # noqa\n")], "a mark");
    assert_eq!(failing(&base, &repo.measure()), ["suppressions"], "the mark that is gone pays for none");
}

#[test]
fn a_line_with_other_words_belongs_to_a_copy_when_it_stands_in_its_place() {
    let of = |middle: &str| {
        let text = setup("average", "2");
        let at = text.match_indices('\n').nth(4).expect("the text has more lines").0;
        format!("{}\n    {middle}{}", &text[..at], &text[at..])
    };
    let found = |other: &str| copied(&[("tests/a.py", &of("walk(road)")), ("tests/b.py", &of(other))]);
    assert_eq!(found("swim(lake)"), 2 * 11, "a line of the same form");
    assert_eq!(found("swim(lake).far"), 2 * 10, "a line of another form");
    let end = |last: &str| format!("{}\n    {last}\n", setup("average", "2").trim_end());
    let found = |other: &str| copied(&[("tests/a.py", &end("walk(road)")), ("tests/b.py", &end(other))]);
    assert_eq!(found("walk(road)"), 2 * 11);
    assert_eq!(found("swim(lake)"), 2 * 10, "at the end it can be there by chance");
}

#[test]
fn six_lines_are_the_shortest_copy() {
    let text = "north = south(east, west, river)\nlake[stone] = cloud + wind - rain\nif snow < leaf: root(moss, fern)\n\
                clay.sand(gravel).silt(loam, peat)\nfor iron in steel: copper -= zinc\n{brass: silver, gold: nickel}\n";
    let found = |text: &str| copied(&[("tests/a.py", text), ("tests/b.py", text)]);
    assert_eq!(found(text), 2 * 6);
    assert_eq!(found(&text[text.find("lake").expect("it is there")..]), 0);
}
