use crate::common::{Files, keys, measured};

fn idle(files: Files) -> Vec<String> {
    keys(&measured(files), "idle_code")
}

/// What is found in one file, without its name.
fn one(name: &str, text: &str) -> Vec<String> {
    idle(&[(name, text)]).iter().map(|item| item[name.len() + 2..].to_owned()).collect()
}

const NONE: [&str; 0] = [];

#[test]
fn a_branch_that_changes_nothing() {
    for (name, text) in [
        ("a.py", "def a(b):\n    if b:\n        return 1\n    return 1\n"),
        ("a.py", "def a(b):\n    if b:\n        c()\n    elif d:\n        # why\n        return 1\n\n    return 1\n"),
        ("a.py", "if b:\n    c(1)\nelse:\n    c(1)\nd()\n"),
        ("a.go", "func a() int {\n\tif b() {\n\t\treturn 1\n\t}\n\treturn 1\n}\n"),
        ("a.go", "func a() {\n\tif b() {\n\t\tc(1)\n\t} else {\n\t\tc(1)\n\t}\n}\n"),
        ("a.js", "function a(b) {\n  if (b) return 1;\n  return 1;\n}\n"),
        ("a_test.go", "func a() int {\n\tif b() {\n\t\treturn 1\n\t}\n\treturn 1\n}\n"),
    ] {
        let found = one(name, text);
        assert_eq!(found.len(), 1, "{text}");
        assert!(found[0].starts_with("changes nothing: "), "{found:?}");
    }
    for (name, text) in [
        ("a.py", "def a(b):\n    if b:\n        return 2\n    return 1\n"),
        ("a.py", "def a(b):\n    if b:\n        c()\n        return 1\n    return 1\n"),
        ("a.py", "def a(b):\n    if b:\n        return 1\n    d()\n    return 1\n"),
        ("a.py", "def a(b):\n    if b:\n        c()\n    c()\n"),
        ("a.py", "for b in c:\n    if b:\n        return 1\nreturn 1\n"),
        ("a.py", "if b:\n    c(1)\nelse:\n    c(1)\n    d()\n"),
        ("a.py", "if b:\n    c(1)\nelse:\n    c(2)\n"),
        ("a.go", "func a() int {\n\tif b() {\n\t\treturn 1\n\t}\n\treturn 0\n}\n"),
        ("a.js", "function a(b) {\n  if (b) return 2;\n  return 1;\n}\n"),
        // The text of another program.
        ("a.py", "TEXT = '''\nif b:\n    return 1\nreturn 1\n'''\nprint(TEXT)\n"),
        ("a.sh", "if b; then\n  return 1\nfi\nreturn 1\n"),
        // Lines that do not stand further in are no body.
        ("a.js", "if (b) c();\nreturn 1;\nreturn 1;\n"),
        ("a.js", "if (b) {\nc();\n} else {\nc();\nd();\n}\n"),
        ("a.sh", "cat <<END\nif b:\n    c(1)\nelse:\n    c(1)\nd()\nEND\n"),
        ("a.md", "if b:\n    c(1)\nelse:\n    c(1)\nd()\n"),
        ("a.yml", "if b:\n    c(1)\nelse:\n    c(1)\nd()\n"),
        ("testdata/a.go", "func a() int {\n\tif b() {\n\t\treturn 1\n\t}\n\treturn 1\n}\n"),
    ] {
        assert_eq!(one(name, text), NONE, "{text}");
    }
}

#[test]
fn an_error_that_is_dropped() {
    let python = |head: &str, body: &str| one("a.py", &format!("try:\n    a()\n{head}\n    {body}\n"));
    for head in ["except:", "except Exception:", "except (BaseException) as error:"] {
        assert_eq!(python(head, "pass"), [format!("drops the error: {head}")]);
    }
    assert_eq!(python("except KeyError:", "pass"), NONE);
    assert_eq!(python("except Exception:", "return None"), NONE);
    // A loop goes on with its next element.
    assert_eq!(python("except Exception:", "continue"), NONE);
    assert_eq!(python("except Exception:", "# The cache is not needed.\n    pass"), NONE);
    assert_eq!(python("except Exception:  # The cache is not needed.", "pass"), NONE);
    assert_eq!(one("a.js", "try {\n  a();\n} catch (error) {\n}\n").len(), 1);
    assert_eq!(one("a.js", "try { a(); } catch {}\n").len(), 1);
    assert_eq!(one("a.js", "try {\n  a();\n} catch {\n  // Storage can be off.\n}\n"), NONE);
    assert_eq!(one("a.js", "try {\n  a();\n} catch {\n  b();\n}\n"), NONE);
    assert_eq!(one("a.go", "if err != nil {\n}\n").len(), 1);
    assert_eq!(one("a.js", "// try { a(); } catch {}\n"), NONE);
    assert_eq!(one("a.go", "if err != nil {\n\treturn err\n}\n"), NONE);
}

#[test]
fn the_item_has_the_line_that_does_nothing() {
    let found = measured(&[("a.py", "\ndef a():\n    b()\n\n    if c:\n        return 1\n    return 1\n")]);
    assert_eq!(found.all("idle_code").iter().map(|item| item.line).collect::<Vec<_>>(), [5]);
}

#[test]
fn a_mark_opens_a_text_only_where_it_is_code() {
    let count = |open: &str, close: &str| {
        let text = format!("a({open}\nif (b) {{\n  c(1);\n}} else {{\n  c(1);\n}}\n{close});\n");
        one("a.js", &text).len()
    };
    assert_eq!(count("`", "`"), 0, "the text of another program");
    assert_eq!(count("1", "1"), 1);
    assert_eq!(count("1 // a ` mark", "1 // a ` mark"), 1, "in a comment");
    assert_eq!(count("\"a ` mark\"", "\"a ` mark\""), 1, "in a text of one line");
    assert_eq!(count("\"", "\""), 1, "such a text ends with its line");
}
