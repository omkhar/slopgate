use crate::common::{Files, failing, keys, measured};

fn hollow(files: Files) -> Vec<String> {
    keys(&measured(files), "hollow_tests")
}

fn python(body: &str) -> Vec<String> {
    let text = format!("import unittest\n\nimport app\n\n\nclass AppTest(unittest.TestCase):\n{body}");
    hollow(&[("app.py", "LIMIT = 3\n"), ("tests/test_app.py", &text)])
}

fn javascript(text: &str) -> Vec<String> {
    hollow(&[("run.js", "export const run = 1;\n"), ("test/run.test.js", text)])
}

fn go(text: &str) -> Vec<String> {
    hollow(&[("run.go", "package a\n\nconst limit = 3\n"), ("run_test.go", text)])
}

#[test]
fn a_test_that_does_nothing() {
    let found = ["tests/test_app.py: checks nothing: test_run"];
    assert_eq!(python("    def test_run(self):\n        # assert app.run()\n        pass\n"), found);
    assert_eq!(python("    def test_run(self):\n        \"\"\"Run (it).\"\"\"\n        value = 1\n"), found);
    assert_eq!(go("func TestRun(t *testing.T) {\n\t_ = limit\n}\n"), ["run_test.go: checks nothing: TestRun"]);
    assert_eq!(javascript("test('runs', () => {\n  let a = 1;\n});\n"), ["test/run.test.js: checks nothing: 'runs'"]);
    let rust =
        |head: &str, body: &str| hollow(&[("src/run.rs", &format!("#[test]\nfn runs(){head} {{\n    {body}\n}}\n"))]);
    assert_eq!(rust("", "let _ = 1;"), ["src/run.rs: checks nothing: runs"]);
    // A test that runs the program can fail, whatever holds the check.
    for body in [
        "import app.run",
        "from app import run",
        "app.run()",
        "assert LIMIT",
        "with app.reader:\n            pass",
        "value = app.table['a']",
    ] {
        assert_eq!(python(&format!("    def test_run(self):\n        {body}\n")).len(), 0, "{body}");
    }
    assert_eq!(python("    def test_run(self, client):\n        pass\n").len(), 0, "a fixture runs it");
    assert_eq!(python("    @patch('app.run')\n    def test_run(self):\n        pass\n").len(), 0);
    for body in ["t.is(add(1, 2), 3);", "t.end();", "await page;", "run();"] {
        assert_eq!(javascript(&format!("test('adds', async t => {{\n  {body}\n}});\n")).len(), 0, "{body}");
    }
    assert_eq!(javascript("test('adds', t => { t.is(add(1, 2), 3) });\n").len(), 0);
    assert_eq!(go("func TestTable(t *testing.T) { run(t) }\nfunc TestRuns(t *testing.T) {\n\tmain()\n}\n").len(), 0);
    for body in ["snapshot![run];", "run();", "let _ = LIMIT?;"] {
        assert_eq!(rust(" -> Result<(), Error>", body).len(), 0, "{body}");
    }
}

#[test]
fn where_a_test_ends() {
    // Lines at the left edge inside quotes belong to the test.
    let nothing = ["tests/test_app.py: checks nothing: test_a"];
    let text = "    def test_a(self):\n        text = \"\"\"\na\n\"\"\"\n        text += '''\nb\n'''\n";
    assert_eq!(python(&format!("{text}        assert app.run(text)\n")).len(), 0);
    let next = "\n    def test_b(self):\n        assert app.run()\n";
    assert_eq!(python(&format!("{text}{next}")), nothing);
    assert_eq!(python(&format!("    def test_a(self):\n        text = \"\"\"a\"\"\"\n{next}")), nothing);
    let head = "    def test_a(\n        self,\n    ):\n        assert app.run()\n";
    assert_eq!(python(head).len(), 0);
    let two = "test('a', () => {\n  let a = 1;\n});\ntest('b', () => {\n  expect(run()).toBe(1);\n});\n";
    assert_eq!(javascript(two), ["test/run.test.js: checks nothing: 'a'"]);
}

#[test]
fn a_check_that_cannot_fail() {
    for check in [
        "self.assertTrue(True)",
        "assert True",
        "self.assertEqual(value, value)",
        "assert value == value",
        "assert value or True",
        "self.assertGreaterEqual(len(value), 0)",
    ] {
        let found = python(&format!("    def test_run(self):\n        value = app.run()\n        {check}\n"));
        assert_eq!(found, [format!("tests/test_app.py: cannot fail: {check}")]);
    }
    for check in ["self.assertTrue(value)", "self.assertEqual(value, other)", "self.assertGreaterEqual(len(value), 1)"]
    {
        assert_eq!(python(&format!("    def test_run(self):\n        value = app.run()\n        {check}\n")).len(), 0);
    }
    assert_eq!(javascript("test('runs', () => {\n  run();\n  expect(true).toBe(true);\n});\n").len(), 1);
    assert_eq!(python("    def test_run(self):\n        assert app.run('assert True') == 'a'\n").len(), 0);
    assert_eq!(python("    def test_run(self):\n        self.assertEqual('a', 'b')\n").len(), 0);
    let caught = |error: &str| {
        python(&format!(
            "    def test_run(self):\n        try:\n            assert app.run()\n        except {error}:\n            pass\n"
        ))
    };
    assert_eq!(caught("Exception"), ["tests/test_app.py: cannot fail: test_run"]);
    assert_eq!(caught("ImportError").len(), 0);
}

#[test]
fn a_test_that_is_switched_off() {
    let test = "    def test_run(self):\n        self.assertEqual(app.run(), 1)\n";
    for (off, found) in
        [("", 1), ("('')", 1), ("(reason='')", 1), ("(why)", 1), ("('slow')", 0), ("(reason='slow')", 0)]
    {
        assert_eq!(python(&format!("    @unittest.skip{off}\n{test}")).len(), found, "{off}");
        assert_eq!(python(&format!("    @pytest.mark.skip{off}\n{test}")).len(), found, "{off}");
    }
    assert_eq!(python(&format!("    @unittest.skipUnless(HAS_NET, 'needs a network')\n{test}")).len(), 0);
    for (off, found) in [("self.skipTest('')", 1), ("self.skipTest('slow')", 0), ("pytest.skip(why)", 1)] {
        let text = format!("    def test_run(self):\n        {off}\n        assert app.run() == 1\n");
        assert_eq!(python(&text).len(), found, "{off}");
    }
    let check = "\tif run() != 1 {\n\t\tt.Fatal(1)\n\t}\n}\n";
    for (off, found) in [("t.Skip()", 1), ("t.SkipNow()", 1), ("t.Skip(\"slow\")", 0)] {
        let text = format!("func TestRun(t *testing.T) {{\n\tt.Parallel()\n\t{off}\n{check}");
        assert_eq!(go(&text).len(), found, "{off}");
    }
    let needs = "\tif testing.Short() {\n\t\tt.Skip(\"slow\")\n\t}\n";
    assert_eq!(go(&format!("func TestRun(t *testing.T) {{\n{needs}{check}")).len(), 0);
    for off in [
        "it.skip('a', () => expect(run()).toBe(1));",
        "test('a', { skip: true }, () => expect(run()).toBe(1));",
        "test('a', { todo: true }, () => expect(run()).toBe(1));",
        "it.todo('a');",
    ] {
        assert_eq!(javascript(&format!("{off}\n")), [format!("test/run.test.js: switched off: {off}")]);
    }
    assert_eq!(javascript("test('a', { skip: !process.env.NET }, () => expect(run()).toBe(1));\n").len(), 0);
    assert_eq!(hollow(&[("tests/run.rs", "#[test]\n#[ignore]\nfn runs() {\n    assert_eq!(run(), 1);\n}\n")]).len(), 1);
    let why = "#[test]\n#[ignore = \"needs a database\"]\nfn runs() {\n    assert_eq!(run(), 1);\n}\n";
    assert_eq!(hollow(&[("tests/run.rs", why)]).len(), 0);
}

#[test]
fn a_test_that_repeats_another() {
    let test = |name: &str, value: u8| {
        format!("    def test_{name}(self):\n        self.assertEqual(app.run({value}), 1)\n\n")
    };
    assert_eq!(python(&(test("a", 1) + &test("b", 1))), ["tests/test_app.py: the same as another test: test_b"]);
    assert_eq!(python(&(test("a", 1) + &test("b", 2))).len(), 0);
    // Another class can prepare something else, and a decorator can bring other values.
    assert_eq!(python(&format!("{}class OtherTest(Base):\n{}", test("a", 1), test("b", 1))).len(), 0);
    assert_eq!(python(&format!("{}    @given(2)\n{}", test("a", 1), test("b", 1))).len(), 0);
    let test = |name: &str, words: &str| {
        format!("func Test{name}(t *testing.T) {{\n\tif run() != 1 {{\n\t\tt.Fatalf(\"{words}\", 1)\n\t}}\n}}\n\n")
    };
    assert_eq!(go(&(test("A", "no %d") + &test("B", "for others no %d"))).len(), 1);
}

#[test]
fn what_makes_two_tests_the_same() {
    let count = |name: &str, text: &str| {
        hollow(&[(name, text)]).iter().filter(|item| item.contains("the same as another test")).count()
    };
    for (name, text) in [
        (
            "tests/test_a.py",
            "def test_a():\n    assert run(1)\n\ndef test_b():\n    \"\"\"Another name.\"\"\"\n    # why\n    assert run(1)\n",
        ),
        (
            "tests/test_a.py",
            "class A:\n    async def test_a(self):\n        assert run(1)\n    async def test_b(self):\n        assert run(1)\n",
        ),
        ("tests/test_a.py", "@slow\ndef test_a():\n    assert run(1)\n\n@slow\ndef test_b():\n    assert run(1)\n"),
        (
            "a.test.js",
            "describe('a', () => {\n  it('one', () => {\n    expect(run(1)).toBe(2);\n  });\n  it(\"two\", () => {\n    expect(run(1)).toBe(2);\n  });\n});\n",
        ),
        (
            "a.test.js",
            "test(`one`, () => {\n  expect(run(1)).toBe(2);\n});\ntest(`two`, () => {\n  expect(run(1)).toBe(2);\n});\n",
        ),
    ] {
        assert_eq!(count(name, text), 1, "{text}");
    }
    for (name, text) in [
        ("tests/test_a.py", "def test_a(old):\n    assert run(1)\n\ndef test_b(new):\n    assert run(1)\n"),
        (
            "tests/test_a.py",
            "def test_a():\n    assert run(\n        \"\"\"a\"\"\"\n    )\n\ndef test_b():\n    assert run(\n        \"\"\"b\"\"\"\n    )\n",
        ),
        (
            "tests/test_a.py",
            "@each(\n    1,\n)\ndef test_a(n):\n    assert run(n)\n\n@each(\n    2,\n)\ndef test_b(n):\n    assert run(n)\n",
        ),
        (
            "tests/test_a.py",
            "class A(Old):\n    def test_a(self):\n        assert run(1)\n\nclass B(New):\n    def test_a(self):\n        assert run(1)\n",
        ),
        (
            "tests/test_a.py",
            "def test_a():\n    assert run(\"\"\"\none\n\"\"\")\n\ndef test_b():\n    assert run(\"\"\"\ntwo\n\"\"\")\n",
        ),
        ("a.test.js", "test('one', () => expect(run(1)).toBe(1));\ntest('two', () => expect(run(1)).toBe(1));\n"),
    ] {
        assert_eq!(count(name, text), 0, "{text}");
    }
}

const GREP: &str = "import pathlib\n\nROOT = pathlib.Path(__file__).parent.parent\nTEXT = (ROOT / 'scripts' / 'a.sh').read_text()\n\ndef test_strict():\n    assert 'set -eu' in TEXT\n";

#[test]
fn a_test_that_only_reads_the_source_or_the_documentation() {
    let text = |text: &str| hollow(&[("tests/test_a.py", text), ("app.py", "LIMIT = 3\n")]);
    assert_eq!(text(GREP), ["tests/test_a.py: reads only text: test_strict"]);
    assert_eq!(text(&GREP.replace("a.sh", "README.md")).len(), 1);
    // A file of settings can only be read.
    assert_eq!(text(&GREP.replace("a.sh", "nginx.conf")).len(), 0);
    // The program runs, or its own values are compared with the text.
    assert_eq!(
        text(&format!("import subprocess\n{GREP}    assert subprocess.run(['a.sh']).returncode == 0\n")).len(),
        0
    );
    assert_eq!(text(&format!("import app\n{GREP}    assert str(app.LIMIT) in TEXT\n")).len(), 0);
    let two = "OTHER = (ROOT / 'b.sh').read_text()\n\ndef test_strict():\n    assert OTHER == TEXT\n";
    assert_eq!(text(&GREP.replace("def test_strict():\n    assert 'set -eu' in TEXT\n", two)).len(), 0);
}

#[test]
fn what_makes_a_text_test_a_check() {
    let count = |head: &str, check: &str| {
        let text =
            GREP.replace("def test_strict", &format!("OTHER = (ROOT / 'b.sh').read_text()\n{head}\ndef test_strict"));
        hollow(&[("tests/test_a.py", &text.replace("'set -eu' in TEXT", check)), ("app.py", "LIMIT = 3\n")]).len()
    };
    assert_eq!(count("", "TEXT == 'set -eu'"), 1);
    assert_eq!(count("", "same.assertEqual(TEXT, 'set -eu') is None"), 1);
    assert_eq!(count("", "'set -eu' in TEXT + OTHER"), 1);
    assert_eq!(count("", "OTHER == TEXT"), 0);
    assert_eq!(count("import app\nLIMIT = str(app.LIMIT)\n", "LIMIT in TEXT"), 0);
    assert_eq!(count("def out(name):\n    return subprocess.check_output([name])\n", "'usage' in out('a.sh')"), 0);
    assert_eq!(count("def out(name):\n    return open(name).read()\n", "'usage' in out('a.sh')"), 1);
    let js = "import { LIMIT } from \"../run.js\";\n\ntest('limit', async () => {\n  const text = await readFile('README.md', 'utf8');\n  assert.ok(text.includes(LIMIT));\n});\n";
    assert_eq!(javascript(js).len(), 0);
    assert_eq!(javascript(&js.replace("(LIMIT)", "('3')")).len(), 1);
}

#[test]
fn names_stay_in_their_class_and_folder() {
    let class = |name: &str, file: &str| {
        format!(
            "class {name}(unittest.TestCase):\n    def setUp(self):\n        self.src = open(\n            '{file}',\n        ).read()\n\n    def test_a(self):\n        self.assertIn('{file} a', self.src)\n\n    def test_b(self):\n        self.assertIn('{file} b', self.src)\n\n"
        )
    };
    let text = class("A", "a.log") + &class("B", "b.sh") + &class("C", "c.conf");
    let measured = measured(&[("tests/test_a.py", &text)]);
    let lines: Vec<usize> = measured.all("hollow_tests").iter().map(|item| item.line).collect();
    assert_eq!(lines, [19, 22]);
    let test = "package a\n\nfunc TestGuide(t *testing.T) {\n\tguide, _ := os.ReadFile(\"README.md\")\n\tif !strings.Contains(string(guide), limit) {\n\t\tt.Fatal(1)\n\t}\n}\n";
    let limit = "package a\n\nconst limit = \"3\"\n";
    assert_eq!(hollow(&[("a/run_test.go", test), ("a/run.go", limit)]).len(), 0);
    assert_eq!(hollow(&[("a/run_test.go", test), ("b/run.go", limit)]).len(), 1);
}

#[test]
fn an_item_has_the_line_of_the_check() {
    let measured = measured(&[("tests/test_a.py", "\n\ndef test_run():\n    run()\n    assert True\n")]);
    assert_eq!(measured.all("hollow_tests")[0].line, 5);
}

#[test]
fn a_text_test_beside_others_counts() {
    let other = "\ndef test_run():\n    assert app.run() == 1\n";
    let second = "\ndef test_trap():\n    assert 'trap' in TEXT\n";
    let count = |text: String| hollow(&[("tests/test_a.py", &text)]).len();
    assert_eq!(count(format!("{GREP}{other}")), 1);
    assert_eq!(count(format!("{GREP}{other}{second}")), 2);
}

#[test]
fn text_is_followed_through_helpers_and_fields() {
    let js = "const read = (name) => readFile(path.join(root, name), 'utf8');\n\ntest('strict', async () => {\n  const src = await read('a.sh');\n  assert.match(src, /set -eu\\(/);\n});\n";
    assert_eq!(javascript(js), ["test/run.test.js: reads only text: 'strict'"]);
    let helper = "package a\n\nfunc mustRead(t *testing.T, name string) string {\n\tbody, err := os.ReadFile(name)\n\tif err != nil {\n\t\tt.Fatal(err)\n\t}\n\treturn string(body)\n}\n";
    let test = "package a\n\nfunc TestGuide(t *testing.T) {\n\tguide := mustRead(t, \"README.md\")\n\tif !strings.Contains(guide, \"three\") {\n\t\tt.Fatal(1)\n\t}\n}\n";
    let files = |test: &str| {
        hollow(&[("run.go", "package a\n\nconst limit = 3\n"), ("help_test.go", helper), ("run_test.go", test)])
    };
    assert_eq!(files(test), ["run_test.go: reads only text: TestGuide"]);
    assert_eq!(files(&test.replace("\"three\"", "fmt.Sprint(limit)")).len(), 0);
    assert_eq!(files(&test.replace("\"three\"", "limit")).len(), 0);
    let field = "    def setUp(self):\n        self.src = open('a.sh').read()\n\n    def test_strict(self):\n        self.assertIn('set -eu', self.src)\n";
    assert_eq!(python(field), ["tests/test_app.py: reads only text: test_strict"]);
}

#[test]
fn a_file_whose_tests_go_on_too_long_cannot_be_read() {
    let run = |file: &str, text: &str| {
        let found = measured(&[("run.js", "export const run = 1;\n"), (file, text)]);
        (keys(&found, "unmeasured_files"), keys(&found, "hollow_tests").len())
    };
    // No test has an end, so each goes on to the end of the file.
    let name = "test/run.test.js";
    let unread = vec![format!("{name}: cannot be read")];
    assert_eq!(run(name, &"it('a', () => {\n".repeat(2000)).0, unread);
    // Tests in groups that stand in each other are read, and so is a long file.
    let test = |n: usize| format!("        it('a{n}', () => {{\n          let a = {n};\n        }});\n");
    let tests: String = (0..3000).map(test).collect();
    let nested = format!("describe('a', () => {{\n    describe('b', () => {{\n{tests}    }});\n}});\n");
    assert_eq!(run(name, &nested), (vec![], 3000));
    // Helpers without an end.
    let helpers = |count: usize| {
        let open: String = (0..count).map(|n| format!("function h{n}() {{\n")).collect();
        format!("it('a', () => {{\n  run();\n}});\n{open}")
    };
    assert_eq!(run(name, &helpers(2000)).0, unread);
    assert_eq!(run(name, &helpers(20)).0, [""; 0]);
}

#[test]
fn a_long_chain_of_helpers_is_followed_to_its_end() {
    let of = |last: &str| {
        let chain = |n: usize| format!("def read{n}(path):\n    return read{}(path)\n\n\n", n + 1);
        let chain: String = (0..500).map(chain).collect();
        let end = format!("def read500(path):\n    return {last}\n\n\n");
        let test = |name: &str| format!("def test_{name}():\n    assert \"{name}\" in read0(\"app.py\")\n\n\n");
        let text = format!("{chain}{end}{}{}", test("one"), test("two"));
        hollow(&[("app.py", "one = 1\ntwo = 2\n"), ("tests/test_app.py", &text)]).len()
    };
    assert_eq!(of("open(path).read()"), 2);
    assert_eq!(of("run(path)"), 0, "the program runs at the end");
}

#[test]
fn an_edit_of_code_that_nobody_can_read_needs_a_decision() {
    let endless = "it('a', () => {\n".repeat(2000);
    let stops = |name: &str, before: &str, after: &str| {
        failing(&measured(&[(name, before), ("a.md", "a")]), &measured(&[(name, after), ("a.md", "b")]))
    };
    let name = "test/run.test.js";
    let off = format!("{endless}it('b', () => {{\n  run();\n}});\n");
    assert_eq!(stops(name, &endless, &off), ["unmeasured_files"]);
    assert_eq!(stops(name, &endless, &endless), [""; 0]);
    // When it can be read again, its tests count.
    assert_eq!(stops(name, &endless, "it('b', () => {\n  let a = 1;\n});\n"), ["hollow_tests"]);
    assert_eq!(stops(name, &endless, "it('b', () => {\n  assert.ok(run());\n});\n"), [""; 0]);
    let long = |line: &str| line.repeat((1 << 20) / line.len() + 1);
    assert_eq!(stops("run.py", &long("a = 1\n"), &long("a = 2\n")), ["unmeasured_files"]);
    assert_eq!(stops("data.json", &long("[1]\n"), &long("[2]\n")), [""; 0], "data is no code");
    // A large file that goes pays for no edit of another one.
    let side = |text: &str, files: Files| measured(&[&[("run.py", text)][..], files].concat());
    let data = long("[1]\n");
    let before = side(&long("a = 1\n"), &[("data.json", &data)]);
    assert_eq!(failing(&before, &side(&long("a = 2\n"), &[])), ["unmeasured_files"]);
    assert_eq!(failing(&before, &side(&long("a = 1\n"), &[])), [""; 0]);
}

#[test]
fn a_name_in_a_pattern_is_no_call() {
    let count = |check: &str| {
        let text = format!(
            "test('strict', async () => {{\n  const src = await readFile('a.sh', 'utf8');\n  assert.match(src, {check});\n}});\n"
        );
        javascript(&text).len()
    };
    for pattern in [
        "/Go(a)/",
        "/a Go(a)/gi",
        "/\\/Go(a)/",
        "/a\\/Go(a)/",
        "/[/]Go(a)/",
        "/a[b\\]/]Go(a)/",
        "/a/, /Go(a)/",
        "/a/g , /b/i , /Go(a)/",
        "/a][/]Go(a)/",
        // The flag belongs to the pattern, so it is no name of a call.
        "/a/g(b)",
    ] {
        assert_eq!(count(pattern), 1, "{pattern}");
    }
    for call in [
        "Go(a)",
        "a /Go(a)/ b",
        "/a/, Go(a)",
        "/a/gi, Go(a)",
        "/a\\//, Go(a), 1",
        "/[/]/, Go(a), a / b",
        "/* a */ Go(a) /b",
        "/a\n, Go(a), a / b",
        "/a[/, 1\n, Go(a) ]/",
    ] {
        assert_eq!(count(call), 0, "{call}");
    }
}
