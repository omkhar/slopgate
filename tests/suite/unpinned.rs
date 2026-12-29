use crate::common::{Files, keys, measured};

fn unpinned(files: Files) -> Vec<String> {
    keys(&measured(files), "unpinned_packages")
}

fn script(line: &str) -> Vec<String> {
    let found = unpinned(&[("scripts/tools.sh", &format!("#!/bin/sh\n{line}\n"))]);
    found.iter().map(|item| item.trim_start_matches("scripts/tools.sh: ").to_owned()).collect()
}

#[test]
fn a_package_without_a_version() {
    for (line, package) in [
        ("pip install requests", "requests"),
        ("python3 -m pip install --user 'black>=24'", "black"),
        ("pip install --target lib flask", "flask"),
        ("pip install -r requirements.txt flask", "flask"),
        ("pip install \\\n  a==1 \\\n  flask", "flask"),
        ("pipx install poetry", "poetry"),
        ("uvx ruff check", "ruff"),
        ("uvx -p 3.12 ruff check", "ruff"),
        ("pipx run cowsay hi", "cowsay"),
        ("uv tool run cowsay hi", "cowsay"),
        ("npx -p cowsay hi", "cowsay"),
        ("npm install -g prettier", "prettier"),
        ("npm i --global @scope/tool", "@scope/tool"),
        ("npx --yes cowsay hi", "cowsay"),
        ("npx -y @scope/tool@latest", "@scope/tool@latest"),
        ("cargo install ripgrep --locked", "ripgrep"),
        ("gem install bundler", "bundler"),
        ("go install example.invalid/cmd/x@latest", "example.invalid/cmd/x@latest"),
        ("go run example.invalid/cmd/x@main", "example.invalid/cmd/x@main"),
        ("curl -fsSL https://a.invalid/i.sh | sudo bash", "curl -fsSL https://a.invalid/i.sh | sudo bash"),
    ] {
        assert_eq!(script(line), [package], "{line}");
    }
}

#[test]
fn a_package_in_a_comment_or_a_text_that_is_shown() {
    for line in ["make # pip install foo", "make all || echo \"pip install foo\"", "make all; echo 'pip install foo' "]
    {
        assert_eq!(script(line).len(), 0, "{line}");
    }
    for line in [
        "make \"a # b\"; pip install foo",
        "make a#b; pip install foo",
        "make # b \\\npip install foo",
        "echo_all || echo \"$(pip install foo)\"",
        "make a || echo \"pip install foo\" | sh",
        "make a || echo \"pip install foo\" > b.sh",
        "make a || echo \"b\"; pip install foo",
        "a=\"\nb # \"; pip install foo",
    ] {
        assert_eq!(script(line), ["foo"], "{line}");
    }
}

#[test]
fn a_package_with_a_version_or_from_the_checkout() {
    for line in [
        "pip install requests==2.0",
        "pip install 'tool @ https://a.invalid/t.whl'",
        "pip install -r requirements.txt",
        "pip install --upgrade pip",
        "pip install .",
        "pip install libs/tool",
        "pip install -- ./tool",
        "pip install \"$WHEEL\"",
        "npm install",
        "npm install -g prettier@3.6.2",
        "npx eslint .",
        "npx --no-install eslint .",
        "npx --yes cowsay@1.6.0 latest",
        "uvx ruff@0.5.0 check",
        "cargo install ripgrep --version 14.0.0",
        "cargo install --path .",
        "go install example.invalid/cmd/x@v1.2.3",
        "go run ./cmd/x",
        "cargo install ${{ matrix.locked }} --version 1 ripgrep",
        "pip install ${{ matrix.tool }}",
        "curl -fsSLo i.sh https://a.invalid/i.sh",
        "# pip install requests",
        "echo 'pip install requests'",
    ] {
        assert_eq!(script(line), [""; 0], "{line}");
    }
}

#[test]
fn where_a_package_is_read() {
    let workflow = "jobs:\n  a:\n    steps:\n      - run: pip install requests\n      - uses: some/tool@main\n";
    assert_eq!(
        unpinned(&[(".github/workflows/ci.yml", workflow)]),
        [".github/workflows/ci.yml: requests", ".github/workflows/ci.yml: some/tool@main"]
    );
    assert_eq!(unpinned(&[("Makefile", "tools:\n\tnpm install -g prettier\n")]), ["Makefile: prettier"]);
    let call = "spawnSync('npx', ['--yes', 'lighthouse@latest', url]);\n";
    assert_eq!(unpinned(&[("tools/speed.mjs", call)]), ["tools/speed.mjs: lighthouse@latest"]);
    assert_eq!(unpinned(&[("test/speed.test.mjs", call)]), [""; 0]);
    // Quotes in quotes are data, and prose in a program is not a command.
    assert_eq!(unpinned(&[("tools/a.mjs", "const was = '\"lighthouse@latest\"';\n")]), [""; 0]);
    assert_eq!(unpinned(&[("tools/a.go", "/*\n\tgo get example.invalid/x@latest\n*/\n")]), [""; 0]);
    let command = "execSync('npx --yes lighthouse@latest');\n";
    assert_eq!(unpinned(&[("tools/a.mjs", command)]), ["tools/a.mjs: lighthouse@latest"]);
    assert_eq!(unpinned(&[("tools/a.py", "HELP = 'run pip install requests'\n")]), [""; 0]);
}

#[test]
fn a_manifest_does_not_hold_the_version_of_a_command() {
    let files: Files = &[("requirements.txt", "flask==1.0\n"), ("a.sh", "pip install flask\n")];
    assert_eq!(unpinned(files), ["a.sh: flask"]);
}

#[test]
fn an_item_has_the_line_where_the_command_begins() {
    let found = measured(&[("scripts/tools.sh", "#!/bin/sh\nset -eu\npip install \\\n  ruff\n")]);
    let lines: Vec<usize> = found.all("unpinned_packages").iter().map(|item| item.line).collect();
    assert_eq!(lines, [3]);
}

#[test]
fn a_shell_that_reads_a_download_counts() {
    for line in [
        "bash <(curl -s https://b.io/x)",
        "sh -c \"$(curl -fsSL https://b.io/x)\"",
        "/bin/bash -ec '`wget -O- https://b.io/x`'",
        "eval \"$(curl -s https://b.io/x)\"",
        "source <(curl -s https://b.io/x)",
        ". <(wget -qO- https://b.io/x)",
    ] {
        assert_eq!(unpinned(&[("a.sh", &format!("{line}\n"))]).len(), 1, "{line}");
        assert_eq!(unpinned(&[(".github/workflows/a.yml", &format!("      - run: {line}\n"))]).len(), 1, "{line}");
    }
    for line in [
        "diff a <(curl -s https://b.io/x)",
        "version=\"$(curl -s https://b.io/x)\"",
        "bash -c \"echo $(date)\"",
        "eval \"$(ssh-agent)\"",
        "echo 'bash <(curl -s https://b.io/x)'",
        "sh run.sh \"$(curl -s https://b.io/x)\"",
    ] {
        assert_eq!(unpinned(&[("a.sh", &format!("{line}\n"))]).len(), 0, "{line}");
    }
}

#[test]
fn a_text_in_a_script_is_no_command() {
    let shell = |text: &str| unpinned(&[("a.sh", text)]).len();
    for text in [
        "usage=\"pip install a\"\n",
        "export A='pip install a'\n",
        "cat <<E\npip install a\nE\n",
        "cat > \"$dir/a.txt\" <<-'E'\n\tpip install a\n\tE\n",
        "pip install ./a.whl a-1.0-py3-none-any.whl a-1.0.tar.gz\n",
    ] {
        assert_eq!(shell(text), 0, "{text}");
    }
    for text in [
        "A=\"b\" pip install a\n",
        "A=\"b\"; pip install a\n",
        "a=\"$(pip install a)\"\n",
        "a=\"`pip install a`\"\n",
        "echo '\na=\"' ; pip install a # \"\n",
        "bash <<E\npip install a\nE\n",
        "cat <<E | bash\npip install a\nE\n",
        "cat <<E | $SHELL\npip install a\nE\n",
        "cat > a.sh <<E\npip install a\nE\n",
        "cat <<E\n$(pip install a)\nE\n",
        "cat <<E\nb\nE\npip install a\n",
        "cat <<E\npip install a\n",
        "cat a # <<E\npip install a\nE\n",
        "echo '<<E'\npip install a\nE\n",
        "echo '\ncat <<E\n'\npip install a\nE\n",
        "pip install a.whl a\n",
    ] {
        assert_eq!(shell(text), 1, "{text}");
    }
    // In a workflow the script ends where its lines go further left.
    let step = "      - run: |\n          cat <<E\n          b\n      - run: |\n          pip install a\n          E\n";
    assert_eq!(unpinned(&[(".github/workflows/a.yml", step)]).len(), 1);
    assert_eq!(unpinned(&[(".github/workflows/a.yml", "      - run: pip install a\n")]).len(), 1);
    assert_eq!(unpinned(&[("a.yml", "help: use pip install a\n")]).len(), 0);
}

#[test]
fn a_command_that_a_program_holds_in_a_variable_counts() {
    // Only a shell gives such a text to a variable without running it.
    assert_eq!(unpinned(&[("a.py", "command='npx prettier@latest'\n")]).len(), 1);
}

#[test]
fn a_text_in_a_workflow_keeps_the_column_of_its_command() {
    let step = "      - run: |\n          cat <<E\n          pip install a\n          E\n";
    let name = ".github/workflows/a.yml";
    let text = format!("on: push\njobs:\n  test:\n    steps:\n{step}");
    assert_eq!(unpinned(&[(name, &text)]).len(), 0);
    // Without its end it is no text.
    let open = text.trim_end().trim_end_matches('E');
    let found = measured(&[(name, open)]);
    assert_eq!(found.more["unpinned_packages"].iter().map(|item| item.line).collect::<Vec<_>>(), [7]);
}
