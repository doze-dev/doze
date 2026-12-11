//! Every parser has a fuzz target. A parser is marked in its source with a comment:
//!
//! ```text
//! // fuzz:parser fuzz_frame
//! ```
//!
//! and the target `crates/<crate>/fuzz/fuzz_targets/fuzz_frame.rs` must exist. A marker without a target
//! fails the build, so a new parser cannot land unfuzzed.
//!
//! A fuzz workspace is its own workspace, so the root's `[patch.crates-io]` (the vendored crates) does not reach it:
//! one whose lock takes a patched crate from the registry builds against the wrong crate (doze-hcl needs the vendored
//! hcl-edit). That fails here too, read from the locks, with no nightly toolchain or fuzz build needed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MARKER: &str = "// fuzz:parser ";

/// A marked parser: where it is and which target is to cover it.
#[derive(Debug, PartialEq, Eq)]
struct Parser {
    source: PathBuf,
    target: String,
}

pub(crate) fn run() -> ExitCode {
    let mut parsers = Vec::new();
    if let Err(e) = scan(Path::new("crates"), &mut parsers) {
        eprintln!("xtask fuzz-check: {e}");
        return ExitCode::FAILURE;
    }
    let missing: Vec<_> = parsers.iter().filter(|p| !has_target(p)).collect();
    for p in &missing {
        println!(
            "FAIL  {}: no fuzz target `{}`",
            p.source.display(),
            p.target
        );
    }
    println!(
        "fuzz-check: {} parsers, {} without a target",
        parsers.len(),
        missing.len()
    );
    let unpatched = match unpatched() {
        Ok(u) => u,
        Err(e) => {
            eprintln!("xtask fuzz-check: {e}");
            return ExitCode::FAILURE;
        }
    };
    for (lock, name) in &unpatched {
        println!(
            "FAIL  {}: {name} from the registry; give its Cargo.toml the root's [patch.crates-io] line for it",
            lock.display()
        );
    }
    if missing.is_empty() && unpatched.is_empty() && !parsers.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The crate a source file belongs to: `crates/<name>`.
fn crate_dir(source: &Path) -> Option<PathBuf> {
    let mut parts = source.components();
    let first = parts.next()?;
    let name = parts.next()?;
    Some(PathBuf::from(first.as_os_str()).join(name.as_os_str()))
}

fn has_target(p: &Parser) -> bool {
    crate_dir(&p.source).is_some_and(|c| {
        c.join("fuzz/fuzz_targets")
            .join(format!("{}.rs", p.target))
            .is_file()
    })
}

fn markers(source: &Path, text: &str) -> Vec<Parser> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(MARKER))
        .map(|t| Parser {
            source: source.to_path_buf(),
            target: t.trim().to_owned(),
        })
        .collect()
}

fn scan(dir: &Path, out: &mut Vec<Parser>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if !matches!(name, "target" | "corpus" | "artifacts" | "fuzz") {
                scan(&path, out)?;
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.extend(markers(&path, &fs::read_to_string(&path)?));
        }
    }
    Ok(())
}

/// The crates the root patches (`[patch.crates-io]` in Cargo.toml).
fn patched(manifest: &str) -> Vec<String> {
    manifest
        .lines()
        .skip_while(|l| l.trim() != "[patch.crates-io]")
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim().to_owned()))
        .filter(|k| !k.is_empty() && !k.starts_with('#'))
        .collect()
}

/// The packages of a lock named in `names` that come from the registry.
fn from_registry(lock: &str, names: &[String]) -> Vec<String> {
    lock.split("[[package]]")
        .filter(|p| p.contains("source = \"registry+"))
        .filter_map(|p| {
            let name = p.lines().find_map(|l| l.strip_prefix("name = "))?;
            let name = name.trim_matches('"');
            names.iter().any(|n| n == name).then(|| name.to_owned())
        })
        .collect()
}

/// Every fuzz workspace's lock that takes a crate the root patches from the registry.
fn unpatched() -> io::Result<Vec<(PathBuf, String)>> {
    let names = patched(&fs::read_to_string("Cargo.toml")?);
    let mut out = Vec::new();
    for entry in fs::read_dir("crates")? {
        let lock = entry?.path().join("fuzz/Cargo.lock");
        if let Ok(text) = fs::read_to_string(&lock) {
            out.extend(
                from_registry(&text, &names)
                    .into_iter()
                    .map(|n| (lock.clone(), n)),
            );
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fuzz_lock_must_take_the_patched_crates_from_their_paths() {
        let manifest = "[workspace]\n\n[patch.crates-io]\n# why\nhcl-edit = { path = \"vendor/hcl-edit\" }\ngpui-pre = { path = \"v\" }\n\n[workspace.package]\nx = 1\n";
        let names = patched(manifest);
        assert_eq!(names, ["hcl-edit", "gpui-pre"]);
        let lock = "[[package]]\nname = \"hcl-edit\"\nversion = \"0.10.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"fnv\"\nsource = \"registry+https://x\"\n";
        assert_eq!(from_registry(lock, &names), ["hcl-edit"]);
        let fixed = "[[package]]\nname = \"hcl-edit\"\nversion = \"0.10.0\"\ndependencies = []\n";
        assert!(from_registry(fixed, &names).is_empty());
    }

    #[test]
    fn finds_markers() {
        let src = "fn a() {}\n    // fuzz:parser fuzz_frame\nfn b() {}\n// fuzz:parser  fuzz_x \n";
        let got = markers(Path::new("crates/kafka-wire/src/frame.rs"), src);
        assert_eq!(
            got.iter().map(|p| p.target.as_str()).collect::<Vec<_>>(),
            ["fuzz_frame", "fuzz_x"]
        );
    }

    #[test]
    fn a_target_belongs_to_the_crate_of_its_parser() {
        let p = Parser {
            source: PathBuf::from("crates/kafka-wire/src/frame.rs"),
            target: "fuzz_frame".into(),
        };
        assert_eq!(
            crate_dir(&p.source),
            Some(PathBuf::from("crates/kafka-wire"))
        );
    }
}
