use std::path::Path;
use std::process::ExitCode;

use slopgate::{GATED, Result, Tools, gate, measure, workflow_shape};

const USAGE: &str = "\
slopgate: measure slop in a git checkout and refuse a change that adds more.

    slopgate measure [DIR]          print the metrics of DIR as JSON
    slopgate ci                     in GitHub Actions: gate a pull request
    slopgate replay CLONE [COUNT]   print what each of the last COUNT commits made worse
    slopgate same-workflow A B      succeed when two workflows differ only in versions and runners";

fn print_metrics(dir: &str) -> Result<u8> {
    let measured = measure(Path::new(dir), &Tools::from_env())?;
    let mut out: serde_json::Map<String, serde_json::Value> =
        GATED.iter().map(|metric| ((*metric).to_owned(), measured.keys(metric).into())).collect();
    out.insert("logic_lines".to_owned(), measured.logic_lines.into());
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(0)
}

fn same_workflow(a: &str, b: &str) -> Result<u8> {
    let shape = |path: &str| -> Result<String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        Ok(workflow_shape(&text.lines().map(str::to_owned).collect::<Vec<_>>()))
    };
    Ok(u8::from(shape(a)? != shape(b)?))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match args.as_slice() {
        ["measure"] => print_metrics("."),
        ["measure", dir] => print_metrics(dir),
        ["ci"] => gate::ci(Path::new(".")),
        ["replay", clone] => gate::replay(Path::new(clone), 40),
        ["replay", clone, count] => match count.parse() {
            Ok(count) => gate::replay(Path::new(clone), count),
            Err(_) => Ok(64),
        },
        ["same-workflow", a, b] => same_workflow(a, b),
        _ => Ok(64),
    };
    match code {
        Ok(64) => {
            eprintln!("{USAGE}");
            ExitCode::from(64)
        }
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("slopgate: {}", gate::one_line(&error.to_string()));
            ExitCode::from(70)
        }
    }
}
