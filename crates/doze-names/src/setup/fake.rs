//! A stand-in for the part of a Mac that setup's root script changes (feature `fake-store`): the files under a test's
//! own root, and whether launchd runs the network daemon. A plan's script is read line by line and what it does is done
//! here; nothing is given to a shell, launchd is never asked, and a path outside the test's root is left alone (the
//! repair helper's socket and logs are constants under /var). So a test can run a plan, plan again, and see that
//! nothing is ever done twice, as `trust_store::fake` does for the keychain.

use super::Setup;
use std::path::{Path, PathBuf};

/// Applies `script` to the files under `root` and to this thread's network daemon
/// ([`crate::listen::pretend_served`]).
///
/// # Errors
/// A line this stand-in does not know, so a script that grows one is noticed.
pub fn apply(s: &Setup, root: &Path, script: &str) -> Result<(), String> {
    let mut lines = script.lines();
    // The jobs taken down and not yet seen to be gone: launchd refuses to load one again meanwhile.
    let mut leaving: Vec<String> = Vec::new();
    while let Some(line) = lines.next() {
        let mut line = line.to_owned();
        // A quote that is open goes on in the next line: a job's text.
        while line.matches('\'').count() % 2 == 1 {
            let Some(more) = lines.next() else { break };
            line = format!("{line}\n{more}");
        }
        let line = line.trim();
        let line = line.split(" 2>/dev/null").next().unwrap_or(line);
        let w = words(line);
        let Some((verb, args)) = w.split_first() else {
            continue;
        };
        let paths: Vec<PathBuf> = args
            .iter()
            .filter(|a| Path::new(a).starts_with(root))
            .map(PathBuf::from)
            .collect();
        let io = |e: std::io::Error| format!("{line}: {e}");
        match (verb.as_str(), paths.as_slice()) {
            ("launchctl", [job]) if args.first().is_some_and(|a| a == "bootout") => {
                leaving.push(label(job));
                if *job == s.paths.launchd_job {
                    crate::listen::pretend_served(Some(false));
                }
            }
            ("gone", _) => leaving.retain(|l| !args.contains(l)),
            ("gone()", _) => {}
            ("launchctl", [job]) => {
                if leaving.contains(&label(job)) {
                    return Err(format!("loaded while it is still being taken down: {line}"));
                }
                if *job == s.paths.launchd_job {
                    let runs = job.exists() && s.paths.helper.exists();
                    crate::listen::pretend_served(Some(runs));
                }
            }
            ("rm", all) => {
                for p in all {
                    let _ = std::fs::remove_file(p);
                }
            }
            ("mkdir", [dir]) => std::fs::create_dir_all(dir).map_err(io)?,
            // The program is a test's own file, wherever that is.
            ("cp", _) => {
                let [from, to] = args else {
                    return Err(format!("setup's stand-in does not know: {line}"));
                };
                if Path::new(to) == s.paths.helper {
                    return Err(format!("written over a program that runs: {line}"));
                }
                std::fs::copy(from, to).map_err(io)?;
            }
            ("printf", [to]) if args.first().is_some_and(|a| a == "%s") => {
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir).map_err(io)?;
                }
                std::fs::write(to, args.get(1).map_or("", String::as_str)).map_err(io)?;
            }
            ("printf", [to]) => {
                let text = args.first().map(|a| a.replace("\\n", "\n"));
                std::fs::write(to, text.unwrap_or_default()).map_err(io)?;
            }
            ("mv", [from, to]) => std::fs::rename(from, to).map_err(io)?,
            // `trust_store::fake` reads the certificate's lines of a combined script.
            ("security" | "[" | "if" | "fi", _) => {}
            ("set" | "(" | ")" | "chown" | "chmod" | "killall" | "dscacheutil" | "printf", _) => {}
            _ => return Err(format!("setup's stand-in does not know: {line}")),
        }
    }
    Ok(())
}

/// The label of the job at `job`, which is its file's name.
fn label(job: &Path) -> String {
    job.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The words of a line, single quotes taken off.
fn words(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut open) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '\'' => (quoted, open) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if std::mem::take(&mut open) {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => {
                cur.push(c);
                open = true;
            }
        }
    }
    if open {
        out.push(cur);
    }
    out
}
