use crate::common::{failing, keys, measured};

fn items(name: &str, text: &str) -> Vec<String> {
    let found = keys(&measured(&[(name, text)]), "unpinned_packages");
    found.iter().map(|item| item.trim_start_matches(&format!("{name}: ")).to_owned()).collect()
}

fn script(text: &str) -> Vec<String> {
    items("a.sh", &format!("{text}\n"))
}

const RUNS: &str = "a download that runs: https://b.io/x";

#[test]
fn a_download_to_a_file_that_runs_counts() {
    for text in [
        "curl -o f https://b.io/x; sh f",
        "curl -fsSLo ./f https://b.io/x && sudo bash -e f --yes",
        "curl https://b.io/x --output f\nset -e\n. ./f",
        "curl https://b.io/x --output=f\nbash -eo pipefail f",
        "curl https://b.io/x > f\nsource f",
        "curl https://b.io/x >f\nsource f",
        "curl -fsSLO 'https://b.io/x' && chmod +x x && ./x",
        "curl -LO https://b.io/x\nchmod 0755 x\nmv x /bin/x",
        "curl -LO https://b.io/x\nsudo install -m 755 x /bin/x",
        "wget https://b.io/x\nchmod a+x ./x",
        "wget -qO /tmp/f https://b.io/x\n/tmp/f",
        "wget -O \"$D/f\" https://b.io/x\nenv A=1 \"$D/f\"",
        "if ! curl -o f https://b.io/x 2>&1; then exit 1; fi\npython3 -W ignore f",
        "curl -o f https://b.io/x; php f",
        "sudo --user a curl -o f https://b.io/x &>log; ruby -w f",
        "curl -o f https://b.io/x\n\n\n\n\n\n\n\n\n\nsh f",
        "curl -H 'a.b' --retry 5 -o f https://b.io/x; sh f",
        "curl --proxy=http://c.io/y -o f https://b.io/x; sh f",
    ] {
        assert_eq!(script(text), [RUNS], "{text}");
    }
    assert_eq!(script("curl -o f.sh b.io/x; sh f.sh"), ["a download that runs: b.io/x"]);
    let step = "      - run: curl -o f https://b.io/x\n      - run: |\n          sh f\n";
    assert_eq!(items(".github/workflows/a.yml", step), [RUNS]);
    assert_eq!(items("Dockerfile", "RUN curl -o f https://b.io/x \\\n  && sh f\n"), [RUNS]);
    let found = measured(&[("a.sh", "set -e\ncurl -o f https://b.io/x\nchmod +x f\nsh g\n")]);
    assert_eq!(found.all("unpinned_packages").iter().map(|item| item.line).collect::<Vec<_>>(), [2]);
}

#[test]
fn a_download_to_a_file_that_does_not_run() {
    for text in [
        "curl -o f https://b.io/x; sh g",
        "curl -o f https://b.io/x; f",
        "curl -o f https://b.io/x; cat f",
        "curl -o f https://b.io/x; chmod 644 f",
        "curl -o f https://b.io/x; chmod +x g",
        "curl -o f https://b.io/x; chmod_all +x f",
        "curl -o f https://b.io/x; python3 -m json.tool f",
        "curl -o f https://b.io/x; perl -ne print f",
        "curl -o f https://b.io/x; bash -c f",
        "curl https://b.io/x; sh x",
        "curl -o f https://b.io/x\n\n\n\n\n\n\n\n\n\n\nsh f",
        "curl -o f https://b.io/x; # sh f",
        "curl -o f https://b.io/x; echo '; sh f'",
        "wget -qO- https://b.io/x | tar xz; ./x",
    ] {
        assert_eq!(script(text), [""; 0], "{text}");
    }
    // A text for people.
    let form = "body:\n  - value: |\n      curl -o f https://b.io/x\n      python3 f\n";
    assert_eq!(items(".github/ISSUE_TEMPLATE/a.yml", form), [""; 0]);
    assert_eq!(items(".github/workflows/a.yml", form), [RUNS]);
    assert_eq!(items("a.py", "'''\ncurl -o f https://b.io/x\nsh f\n'''\n"), [""; 0]);
}

#[test]
fn a_download_that_somebody_looks_at_or_with_a_version_asks_nothing() {
    for check in [
        "echo \"abc  f\" | sha256sum -c -",
        "echo \"abc  f\" | shasum -a 256 --check",
        "[ \"$(sha512sum f | cut -d' ' -f1)\" = \"$SUM\" ]",
        "cosign verify-blob --key a.pub --signature f.sig f",
        "gpg --verify f.asc f",
        "gh attestation verify f --owner b",
        "openssl dgst -sha256 -signature f.sig f",
        "openssl sha256 f",
        "check_sha256 f",
        "minisign -Vm f",
        "verify_checksum f",
        "./hack/compare-chksum.sh f",
    ] {
        assert_eq!(script(&format!("curl -o f https://b.io/x\n{check}\nsh f")), [""; 0], "{check}");
        // The mode can come before the check.
        assert_eq!(script(&format!("curl -o f https://b.io/x\nchmod +x f\n{check}\n./f")), [""; 0], "{check}");
    }
    assert_eq!(script("curl -o f https://b.io/x\nsh f\nsha256sum -c g"), [RUNS]);
    assert_eq!(script("sha256sum -c g\ncurl -o f https://b.io/x\nsh f"), [RUNS]);
    // The same in one command, in its order.
    for check in [
        "echo 'ab  f' | sha256sum -c -",
        "gpg --batch --verify f.asc f",
        "openssl sha256 f",
        "/usr/bin/openssl sha1 f",
        "a=\"$(sha256sum f | cut -d' ' -f1)\" && [ \"$a\" = b ]",
        "php -r \"if (hash_file('sha384', 'f') !== trim(file_get_contents('g'))) { exit(1); }\"",
        "b3sum --check f.sum",
        "check_file_hash f",
        "checkSha256 f",
        "validate_signature f",
    ] {
        assert_eq!(script(&format!("curl -o f https://b.io/x && {check} && sh f")), [""; 0], "{check}");
        let step = format!("FROM a:1\nRUN curl -o f https://b.io/x \\\n  && {check} \\\n  && sh f\n");
        assert_eq!(items("Dockerfile", &step), [""; 0], "{check}");
    }
    assert_eq!(script("curl https://b.io/x | tee f | sha384sum -c f.sig && php f"), [""; 0]);
    for line in [
        "curl -o f https://b.io/x && sh f && sha256sum -c g",
        "sha256sum -c g && curl -o f https://b.io/x && sh f",
        "curl -o f https://b.io/x && openssl version && sh f",
        "curl -o verify.sh https://b.io/x && sh verify.sh",
    ] {
        assert_eq!(script(line), [RUNS], "{line}");
    }
    let commit = "a1".repeat(20);
    for from in [
        "https://b.io/v1.2/x",
        "https://b.io/x-2025-01-20",
        "https://b.io/20250120/x",
        "https://b.io/$V/x",
        "\"$URL\"",
        "http://localhost:80/x",
        "https://github.com/a/b/releases/download/v3/f",
        "https://github.com/a/b/releases/download/r12/f",
        "https://github.com/a/b/releases/download/b4000/f",
        &format!("https://b.io/{commit}/x"),
    ] {
        assert_eq!(script(&format!("curl --retry 5 -o f {from}\nsh f")), [""; 0], "{from}");
    }
    // A variable for the system does not make it fixed.
    for from in [
        "https://b.io/releases/latest/download/x-$(uname -m)",
        "https://b.io/a/main/x-$ARCH",
        "https://b.io/$(curl -s https://b.io/new)/x-$ARCH",
    ] {
        assert_eq!(script(&format!("curl -o f \"{from}\"\nsh f")), [format!("a download that runs: {from}")]);
    }
}

#[test]
fn more_ways_to_run_what_a_pipe_brings() {
    for end in [
        "| sudo --user a sh",
        "| X=\"1 2\" sh",
        "| X=\"$2\" bash -s -- --yes",
        "| X=\"$2\" bash -es a",
        "| tee >(sh)",
        "| tee f >(sudo bash) | wc",
        "> >(sh)",
        "| python3 -X utf8 -",
        "| python3 -W ignore",
        "| node --input-type=module",
        "| node --input-type=module - a",
        "| gunzip | Y='1' sh > log",
        "| X='1' python3 /dev/stdin a",
        "| X='1' command -p sh",
    ] {
        assert_eq!(script(&format!("curl https://b.io/x {end}")), [RUNS], "{end}");
    }
    assert_eq!(script("wget -qO- https://b.io/x |& X='1' sh"), [RUNS]);
    assert_eq!(script("curl -so- https://b.io/x | X='1' sh"), [RUNS]);
    assert_eq!(script("curl \"$URL\" | X='1' sh"), ["a download that runs: $URL"]);
    for end in [
        "| X=\"1\" sh a.sh",
        "| X=\"1\" jq .",
        "| jq . | X='1' sh",
        "| tee >(wc)",
        "; X='1' sh",
        "|| X='1' sh",
        "| X='1' sh -c a",
        "| X='1' command -v sh",
        "| X='1' command -V sh",
    ] {
        assert_eq!(script(&format!("curl https://b.io/x {end}")), [""; 0], "{end}");
    }
    assert_eq!(script("curl https://b.io/x\\&a | sh"), ["run: curl https://b.io/x\\&a | sh"]);
    // What a pattern finds is one item, and the other download in its line is one too.
    assert_eq!(script("curl https://b.io/y | sh; curl https://b.io/x | X='1' sh"), [RUNS, "curl https://b.io/y | sh"]);
}

#[test]
fn a_download_that_powershell_runs_counts() {
    for line in [
        "irm https://b.io/x | iex",
        "Invoke-WebRequest -useb https://b.io/x | Invoke-Expression",
        "iex (iwr https://b.io/x",
        "Invoke-Expression \"& { $(Invoke-RestMethod https://b.io/x",
        "iex ((New-Object System.Net.WebClient).DownloadString('https://b.io/x'",
    ] {
        assert_eq!(items(".github/workflows/a.yml", &format!("      - run: {line})\n")), [line]);
    }
    for line in [
        "irm https://b.io/x | select a",
        "irm https://b.io/x; iex a",
        "iex $command",
        "iex a; irm https://b.io/x",
        r"/\b(iex|invoke-expression)\b[\s\S]{0,80}\b(irm|iwr)\b/i",
        "irm | iex",
    ] {
        assert_eq!(items(".github/workflows/a.yml", &format!("      - run: {line}\n")), [""; 0], "{line}");
    }
    // No other shell can run it, so there it is a text for a user of Windows.
    for before in ["pwsh -c", "  exec powershell -Command", "then /usr/bin/pwsh -c", "powershell.exe -c"] {
        assert_eq!(script(&format!("{before} 'irm https://b.io/x | iex'")), ["irm https://b.io/x | iex"], "{before}");
    }
    for before in ["MINGW*) err", "error", "echo pwsh -c", "powershell_hint"] {
        assert_eq!(script(&format!("{before} 'irm https://b.io/x | iex'")), [""; 0], "{before}");
    }
}

#[test]
fn a_package_from_an_address_without_a_version_counts() {
    for address in [
        "git+https://b.io/a/b",
        "git+https://b.io/a/b.git@main",
        "git+ssh://git@b.io/a/b",
        "https://b.io/a/archive/main.zip",
        "https://b.io/a.whl",
    ] {
        assert_eq!(script(&format!("pip install -U '{address}'")), [address]);
    }
    assert_eq!(script("pipx install git+https://b.io/a/b#egg=b"), ["git+https://b.io/a/b"]);
    for address in [
        "git+https://b.io/a/b@v1",
        "git+https://b.io/a/b@$COMMIT",
        "git+file:///a/b",
        "http://localhost/a.whl",
        "https://b.io/a-1.2-py3-none-any.whl",
        "https://b.io/$V/a.whl",
        "--index-url https://b.io/a.zip b==1",
    ] {
        assert_eq!(script(&format!("pip install {address}")), [""; 0], "{address}");
    }
}

#[test]
fn a_new_form_pays_for_no_old_one() {
    let url = "https://b.io/x";
    let (old, new) = (format!("curl {url} | sh\n"), format!("curl {url} | X='1' sh\n"));
    assert_eq!(failing(&measured(&[("a.sh", &new)]), &measured(&[("a.sh", &old)])), ["unpinned_packages"]);
    let saved = format!("curl -o f {url}\nsh f\n");
    assert_eq!(failing(&measured(&[("a.sh", &saved)]), &measured(&[("a.sh", &old)])), ["unpinned_packages"]);
    // Another option of the download asks nothing.
    let other = format!("curl -sS -o f {url}\nsh f\n");
    assert_eq!(failing(&measured(&[("a.sh", &saved)]), &measured(&[("a.sh", &other)])), [""; 0]);
}

#[test]
fn a_download_that_runs_counts_in_a_quoted_text_of_yaml() {
    let found = |line: &str| items(".github/workflows/a.yml", &format!("      - {line}\n"));
    let runs = ["a download that runs: https://b.io/x"];
    for line in [
        r#"run: "curl -o f https://b.io/x && sh f""#,
        r#"run: "curl -o f https://b.io/x\n sh \"f\"""#,
        "run: 'curl -o ''f'' https://b.io/x; sh f'",
        r#"{run: "curl -o f https://b.io/x && sh f"}"#,
        "run: ${{ 'curl -o f https://b.io/x && sh f' }}",
    ] {
        assert_eq!(found(line), runs, "{line}");
    }
    assert_eq!(found(r#"name: "curl -o f https://b.io/x && sh f""#), [""; 0]);
    assert_eq!(found(r#"run: "curl -o f https://b.io/x && cat f""#), [""; 0]);
}

#[test]
fn a_copy_that_tee_writes_is_a_download() {
    assert_eq!(script("curl https://b.io/x | tee ./f\nsh f"), ["a download that runs: https://b.io/x"]);
    assert_eq!(
        script("curl https://b.io/x | sed s/a/b/ | sudo tee -a f\nsh f"),
        ["a download that runs: https://b.io/x"]
    );
    assert_eq!(script("curl https://b.io/1.2/x | tee f\nsh f"), [""; 0]);
    assert_eq!(script("curl https://b.io/x | tee f\necho a | tee g\nsh g"), [""; 0]);
}

#[test]
fn a_name_like_a_command_of_powershell_pays_for_no_package() {
    let base = measured(&[("a.sh", "true iex-irm\ntrue iex-irm\n")]);
    assert_eq!(failing(&base, &measured(&[("a.sh", "pip install iex-irm\n")])), ["unpinned_packages"]);
    let base = measured(&[("a.sh", "true iex.io/irm@main\ntrue iex.io/irm@main\n")]);
    assert_eq!(failing(&base, &measured(&[("a.sh", "go run iex.io/irm@main\n")])), ["unpinned_packages"]);
}

#[test]
fn an_expression_is_no_text_in_a_file_that_github_does_not_read() {
    let line = "${{ 'pip' }} install foo";
    assert_eq!(script(line), [""; 0]);
    assert_eq!(items("Dockerfile", &format!("FROM a:1\nRUN {line}\n")), [""; 0]);
    assert_eq!(items(".github/workflows/a.yml", &format!("      - run: {line}\n")), ["foo in a text"]);
}

#[test]
fn the_notes_of_a_release_hold_no_download_to_a_file() {
    let get = "            curl -o f https://b.io/x\n\n            sh f\n";
    let step =
        |keys: &str| items(".github/workflows/a.yml", &format!("on: push\njobs:\n  a:\n    steps:\n{keys}{get}"));
    let with = "      - with:\n          body: |\n";
    for keys in [
        with.to_owned(),
        "      - uses: a/b@v1  # c\n        with:\n          draft: true\n          'body': >-  # x\n".to_owned(),
        format!(
            "      - run: |\n          a\n           \"b\n# c\n      - with: {{a: b}}\n      - 'c'\n      - if: ${{{{ a }}}}\n{with}"
        ),
        format!(
            "      - a: [b, 'c*', \"d]\" ]\n        b: \"c: d\"\n        'c': '|'\n        d: -x y\n      - 1:2\n      -\n        e\n{with}"
        ),
        "      - with:\n          body: |2\n".to_owned(),
    ] {
        assert_eq!(step(&keys), [""; 0], "{keys}");
    }
    for keys in [
        "      - run: |\n",
        "      - run: |\n          body: |\n",
        "      - run: |\n         with:\n          body: |\n",
        "      - body: a\n        run: |\n",
        "      - body: |\n          a\n        run: |\n",
        "      - with:\n          body: |\n            a\n\n        run: |\n",
        "      - with:\n          a-body: |\n",
        "      - env:\n          body: |\n",
        "      - with:\n        env:\n          body: |\n",
        "      - with:\n          a:\n           body: |\n",
        "      - run: curl -o f https://b.io/x && sh f \\\n      - uses: a # \\\n        with: # \\\n          body: | # \\\n",
        "      - a:\n        - with:\n            body: |\n",
        "      - a:\n         with:\n          body: |\n",
        "  b:\n   with:\n          body: |\n",
        "steps:\n      - with:\n          body: |\n",
        // A text whose start is not plain.
        "      - run: &a |\n         with:\n          body: |\n",
        "      - run: !!str |\n         with:\n          body: |\n",
        "      - run:\n         |\n         with:\n          body: |\n",
        "      - run: \"a\n         with:\n          body: |\n",
        "      - run: 'a\n         with:\n          body: |\n",
        "      - run: a # b\\\n\n      - run: a: b \\\n        &b with:\n          body: |\n",
        "      - \"run\": |\n         with:\n          body: |\n",
        "      - ? run\n        : |\n         with:\n          body: |\n",
        "      - a: ['b]\n        with:\n          body: |\n",
        "      -\n        |\n         with:\n          body: |\n",
        "      - a: b\n        --- |\n         with:\n          body: |\n",
        "      - a: [\n        with:\n          body: |\n",
        "      - run: |\n          a # \u{85}        with:\u{85}          body: |\n",
    ] {
        assert_eq!(step(keys), [RUNS], "{keys}");
    }
    let action = |start: &str| items(".github/actions/a/action.yml", &format!("{start}  steps:\n{with}{get}"));
    assert_eq!((action("runs:\n"), action("on:\n")), (vec![], vec![RUNS.to_owned()]));
    assert_eq!(script(&format!("with:\n  body: |\n{get}")), [RUNS]);
    // What a step made a program counts, also when the notes are the end of the file.
    let made = "      - run: curl -o f https://b.io/x && chmod +x f\n      - with:\n          body: |\n            a\n";
    assert_eq!(items(".github/workflows/a.yml", made), [RUNS]);
}

#[test]
fn a_download_that_is_only_opened_does_not_count() {
    let get = |file: &str| format!("curl -o {file} https://b.io/x\n");
    for (file, line) in [
        ("/tmp/r", "print(json.load(open(\"/tmp/r\")))"),
        ("/tmp/r", "with open('/tmp/r', 'rb') as f:"),
        ("a/r", "args=(a/r --b)"),
        ("a/r", "files+=(a/r)"),
        ("a/r.json", "  a/r.json"),
        ("a/r.json", "  - a/r.json"),
        ("a/r.JSON", "a/r.JSON)"),
        ("a/r.tar.gz", "\"a/r.tar.gz\""),
        ("a/r.pem", "chmod 600 a/r.pem\n  a/r.pem"),
        ("a/r.pem", "chmod go-rwx a/r.pem\n  a/r.pem"),
    ] {
        assert_eq!(script(&(get(file) + line)), [""; 0], "{line}");
    }
    for (file, line) in [
        ("a/r", "a/r"),
        ("a/r", "(a/r)"),
        ("a/r", "b && (a/r)"),
        ("a/r", "if (a/r); then b; fi"),
        ("a/r", "if(a/r); then b; fi"),
        ("a/r", "f() { a/r; }"),
        ("a/r", "f() (a/r)"),
        ("a/r", "os.system('a/r')"),
        ("a/r", "b=$(c); (a/r)"),
        ("a/r.json", "sh a/r.json"),
        ("a/r.json", "chmod +x a/r.json"),
        ("a/r.jsonx", "a/r.jsonx"),
        ("a/r.db", "chmod u=rwx,go=rx a/r.db\n./a/r.db"),
        ("a/r.db", "chmod a=rx a/r.db; a/r.db"),
        ("a/r.db", "chmod u+x,g+x a/r.db; a/r.db"),
        ("a/r.db", "chmod -R +x .; a/r.db"),
        ("a/r.db", "find . -name '*.db' -exec chmod +x {} \\;\na/r.db"),
        ("a/r.db", "find . -type f -exec chmod 755 {} +\na/r.db"),
        ("a/r.db", "ls a/*.db | xargs chmod +x; a/r.db"),
        ("a/r.db", "/bin/chmod +x a/r.db; a/r.db"),
        ("a/r.db", "chmod +x a/*.db; a/r.db"),
        ("a/r.db", "(cd a && chmod +x r.db); a/r.db"),
    ] {
        assert_eq!(script(&(get(file) + line)), [RUNS], "{line}");
    }
    assert_eq!(script("get=(curl -o f https://b.io/x)\n\"${get[@]}\"\nsh f"), [RUNS]);
}

#[test]
fn a_backslash_in_a_comment_joins_nothing() {
    for text in [
        "a # \\\ncurl -o f https://b.io/x && sh f",
        "a # \\\ncurl -o f https://b.io/x \\\n  && sh f",
        "curl -o f https://b.io/x # \\\nsh f",
        "a;# \\\ncurl -o f https://b.io/x && sh f",
        "a\t# \\\ncurl -o f https://b.io/x && sh f",
    ] {
        assert_eq!(script(text), [RUNS], "{text}");
    }
    assert_eq!(script("curl -o f https://b.io/x \\\n sh f"), [""; 0]);
    assert_eq!(script("curl -o f https://b.io/x\ncurl -o g https://b.io/y\nsh f # \\\nsh g").len(), 2);
    let flow = "jobs: # \\\n  a:\n    steps: # \\\n      - run: curl -o f https://b.io/x && sh f\n";
    assert_eq!(items(".github/workflows/a.yml", flow), [RUNS]);
}

#[test]
fn a_help_text_holds_no_download_to_a_file() {
    let get = "  curl -o f https://b.io/x && sh f\n";
    for start in [
        "cat >&2 <<EOF",
        "cat 1>&2 <<'EOF'",
        "a() { cat >&2 <<-EOF",
        "cat <<EOF >&2",
        "cat <<EOF\nb\nEOF\ncat >&2 <<EOF",
    ] {
        assert_eq!(script(&format!("{start}\n  $A \\$(b) \\`c\\` \\\n{get}EOF\n")), [""; 0], "{start}");
        // What follows the text is read again.
        assert_eq!(script(&format!("{start}\n{get}EOF\n{get}")), [RUNS], "{start}");
    }
    for text in [
        format!("cat >&2 <<EOF\n$(\n{get})\nEOF"),
        format!("cat >&2 <<EOF\n`\n{get}`\nEOF"),
        format!("cat >&2 <<EOF\n\\\\$(\n{get})\nEOF"),
        format!("cat >&2 <<EOF | sh\n{get}EOF"),
        format!("sh >&2 <<EOF\n{get}EOF"),
        format!("cat >&3 <<EOF\n{get}EOF"),
        format!("echo 'cat >&2 <<EOF'\n{get}"),
        format!("a # cat >&2 <<EOF\n{get}"),
        format!("cat >&2 <<EOF\n{get}"),
        "cat >&2 <<EOF\n  curl \\\n  -o f https://b.io/x\nsh f\n".to_owned(),
        format!("cat >&2 <<EOF\n$\\\n(\n{get})\nEOF"),
        format!("cat >&2 <<E\"O\"F\n  a\nEOF\n{get}cat >&2 <<E\nE\n"),
        format!("cat >&2 <<EOF-A\n  a\nEOF-A\n{get}cat >&2 <<EOF\nEOF\n"),
    ] {
        assert_eq!(script(&text), [RUNS], "{text}");
    }
    assert_eq!(script(&format!("cat >&2 <<EOF-A\n{get}EOF-A\n")), [""; 0]);
    let flow = "jobs:\n  a:\n    steps:\n      - run: cat >&2 <<EOF\n      - run: |\n          curl -o f https://b.io/x\n          sh f\n          EOF\n";
    assert_eq!(items(".github/workflows/a.yml", flow), [RUNS]);
    assert_eq!(script("cat >&2 <<EOF\n  curl -o f https://b.io/x; sh f \\"), [RUNS]);
    // Version 2.5.0 has this one.
    let pipe = "cat >&2 <<EOF\n  curl https://b.io/x | sh\nEOF\n";
    assert_eq!(script(pipe).len(), 1);
}

#[test]
fn a_joined_command_near_the_limit_of_a_pattern_is_read() {
    for size in 4080..4100 {
        for start in ["", "cat >&2 <<EOF\n", "cat <<EOF\n"] {
            let text = format!("{start}{}sh f\n", "a #\\\n".repeat(size / 3));
            script(&text);
            script(&format!("{start}curl -o f https://b.io/{}\nsh f\n", "x".repeat(size)));
        }
    }
    // This one is short enough, and the second reading has more bytes.
    let text = format!("{}curl -o f https://b.io/x && sh f", " #\\\n".repeat(2020));
    assert_eq!(script(&text), [RUNS]);
}

#[test]
fn a_word_about_a_check_checks_nothing() {
    for between in [
        "echo \"Now verifying the system\"",
        "echo \"Verifying $A of \\\"b\\\"\"",
        "printf 'verify\\n' \"checksum\"",
        "b # verified by hand",
        "b --no-verify",
        "SKIP_VERIFY=0 b",
        "VERIFY_CHECKSUM=\"false\" b",
        "- name: Verify and install",
        "  name: Verify it",
    ] {
        assert_eq!(script(&format!("curl -o f https://b.io/x\n{between}\nsh f")), [RUNS], "{between}");
    }
    assert_eq!(script("curl -o f https://b.io/x && echo 'verify' && sh f"), [RUNS]);
    assert_eq!(script("curl -o f https://b.io/x\nVERIFY=no sh f --no-verify"), [RUNS]);
    for check in [
        "echo \"verify\" && gpg --verify f.asc f",
        "echo \"$(sha256sum f)\"",
        "echo \"$A  f\" | sha256sum -c # verify",
        "printf '%s  f' \"$A\" | sha256sum -c -",
        "VERIFY=true verify f",
        "echo \"a # b\"; sha256sum -c \"f # g\"",
        "run: ./verify.sh f",
        "A=\"$(php -r \"echo hash_file('sha384', 'f');\")\"; [ \"$B\" = \"$A\" ]",
        "A=\"$(php -r 'echo hash_file(\"sha384\", $argv[1]);' f)\"",
    ] {
        assert_eq!(script(&format!("curl -o f https://b.io/x\n{check}\nsh f")), [""; 0], "{check}");
    }
}

#[test]
fn a_download_in_a_loop_or_behind_another_output_runs() {
    for text in [
        "until curl -o f https://b.io/x; do sleep 1; done\nsh f",
        "while ! curl -o f https://b.io/x; do sleep 1; done\nsh f",
        "if a; then b\nelif curl -o f https://b.io/x; then sh f; fi",
        "curl -o f https://b.io/x\ntime sh f",
        "wget -qO- https://b.io/x > f\nsh f",
        "wget -qO - https://b.io/x >f\nsh f",
        "curl -o - https://b.io/x 2>&1 >> f\nsh f",
        "curl -o f https://b.io/x\ninstall -Dm755 f b/f",
    ] {
        assert_eq!(script(text), [RUNS], "{text}");
    }
    for text in [
        "wget -qO- https://b.io/x > f\nsh g",
        "wget -qO g https://b.io/x > f\nsh f",
        "wget -qO- https://b.io/x >&2\nsh f",
        "curl -o f https://b.io/x\ninstall -Dm644 f b/f",
    ] {
        assert_eq!(script(text), [""; 0], "{text}");
    }
}

#[test]
fn a_text_hides_nothing_that_another_reader_can_run() {
    let get = "curl -o f https://b.io/x && sh f";
    let help = format!("cat >&2 <<EOF\n{get}\nEOF\n");
    // Only a shell reads such a text.
    assert_eq!(items("a.py", &format!("cat >&2 <<EOF\n{get}\n")), [""; 0]);
    let flow = |text: &str| {
        let text = text.replace('\n', "\n          ");
        items(".github/workflows/a.yml", &format!("jobs:\n  a:\n    steps:\n      - run: |\n          {text}\n"))
    };
    assert_eq!(flow(help.trim_end()), [""; 0]);
    assert_eq!(script(&format!("a: {help}")), [""; 0]);
    // A quote without an end can hold the start of the text.
    let pipe = "cat <<EOF\ncurl https://b.io/x | sh\nEOF";
    assert_eq!(script(pipe), [""; 0]);
    assert_eq!(script(&format!("a \"\nb\n{pipe}")).len(), 1);
    // The next key ends the notes of a release.
    let next = format!(
        "jobs:\n  a:\n    steps:\n      - with:\n          body: |\n            a\n          b: |\n            {get}\n"
    );
    assert_eq!(items(".github/workflows/a.yml", &next), [RUNS]);
}

#[test]
fn a_text_without_an_end_gives_its_line_and_no_item_twice() {
    let found = measured(&[("a.sh", "ls\ncat >&2 <<EOF\ncurl -o f https://b.io/x && sh f\n")]);
    assert_eq!(found.more["unpinned_packages"].iter().map(|item| item.line).collect::<Vec<_>>(), [3]);
    let get = "curl -o f https://b.io/x && sh f";
    for (size, count) in [(4095, 1), (4096, 0)] {
        let found = script(&format!(
            "cat >&2 <<EOF\n{}\\\n{get}",
            "a;".repeat(1000) + &"b".repeat(size - 2001 - get.len()) + ";"
        ));
        assert_eq!(found.iter().filter(|item| *item == RUNS).count(), count, "{size}");
    }
}
