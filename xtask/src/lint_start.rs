//! Every program doze starts is made by `doze_start::program`, so that it has none of doze's open files (that crate says why).
//! A `Command::new` in the sources fails here. One that is meant (a command that is to have the person's own files) says
//! `start:as-is` and why, in its line or the one above it. Tests start what they like.

use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

const MADE: &str = "Command::new(";
const MEANT: &str = "start:as-is";

pub(crate) fn run() -> ExitCode {
    let mut found = Vec::new();
    for dir in ["crates", "apps"] {
        if let Err(e) = look(Path::new(dir), &mut found) {
            eprintln!("xtask lint-start: reading {dir}: {e}");
            return ExitCode::FAILURE;
        }
    }
    found.sort();
    for at in &found {
        println!("FAIL  {at}  (make it with doze_start::program, or say start:as-is and why)");
    }
    println!(
        "lint-start: {} programs made without doze_start::program",
        found.len()
    );
    if found.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn look(dir: &Path, found: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            // Besides tests: the programs that tests start.
            if !matches!(name, "tests" | "examples" | "fuzz" | "target" | "bin") {
                look(&path, found)?;
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            let lines = made_here(&fs::read_to_string(&path)?);
            found.extend(lines.iter().map(|n| format!("{}:{n}", path.display())));
        }
    }
    Ok(())
}

/// The lines of `text` before its tests that make a program and do not say that it is meant.
fn made_here(text: &str) -> Vec<usize> {
    if text.contains("use clap::Command;") {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut above = "";
    let mut lines = (1..).zip(text.lines()).peekable();
    while let Some((n, line)) = lines.next() {
        let tests = line.starts_with("#[cfg(") && line.contains("test");
        if tests && lines.peek().is_some_and(|(_, next)| opens(next)) {
            break;
        }
        if makes(line) && !line.contains(MEANT) && !above.contains(MEANT) {
            found.push(n);
        }
        above = line;
    }
    found
}

/// A module that starts here, with an attribute of its own before it or not.
fn opens(line: &str) -> bool {
    line.starts_with("#[") || line.starts_with("mod ") && line.ends_with('{')
}

fn makes(line: &str) -> bool {
    if line.trim_start().starts_with("//") {
        return false;
    }
    line.match_indices(MADE).any(|(at, _)| {
        let before = line.get(..at).unwrap_or("");
        let of_path = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
        let path = before.rsplit(|c| !of_path(c)).next().unwrap_or("");
        matches!(
            path,
            "" | "process::" | "std::process::" | "tokio::process::"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_made_another_way_is_found() {
        for line in [
            "    let mut c = Command::new(\"lsof\");",
            "std::process::Command::new(x)",
            "tokio::process::Command::new(x)",
        ] {
            assert_eq!(made_here(line), [1], "{line}");
        }
        assert_eq!(made_here("fn a() {}\n\nlet c = Command::new(x);"), [3]);
    }

    #[test]
    fn what_is_meant_or_no_program_passes() {
        for text in [
            "// start:as-is, the person's files\nCommand::new(x)",
            "Command::new(x) // start:as-is, one thread",
            "privesc::PrivilegedCommand::new(x)",
            "clap::Command::new(x)",
            "/// `Command::new(x)`",
            "#[cfg(test)]\nmod tests {\n    Command::new(x)\n}",
            "#[cfg(all(test, unix))]\n#[allow(x)]\nmod tests {\n    Command::new(x)\n}",
        ] {
            assert_eq!(made_here(text), Vec::<usize>::new(), "{text}");
        }
        // A test's own import ends nothing.
        assert_eq!(made_here("#[cfg(test)]\nuse a;\nCommand::new(x)"), [3]);
    }
}
