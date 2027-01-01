//! A folder with no doze.hcl yet (Go `view/empty.go`, `serve.Empty`, `serve.Setup`, the CLI's `setupFolder`): what doze
//! finds there, the three ways to start, and setting it up the way
//! chosen. Nothing starts until the stack is brought up: a folder set up here is recorded stopped, as `doze up` would
//! record it, so the app shows it and Up is one press.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::path::Path;

use doze_display::{self as words, EMPTY_CHOICES, EMPTY_NOTHING_FOUND, STARTER_FILE};

use super::detect::{Detected, Found};
use super::stack::Cli;
use crate::StackKey;

/// The page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Empty {
    pub dir: String,
    pub name: String,
    pub title: String,
    /// "found 2 apps, 1 module · nothing was started", or empty when nothing was recognised.
    pub found: String,
    pub ways: Vec<Way>,
    pub note: String,
    pub items: Vec<Found>,
}

/// One way to start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Way {
    pub n: usize,
    /// `init`, `recipes` or `empty`.
    pub action: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    /// It cannot work here: set up from the repo when nothing in it is recognised.
    pub off: bool,
}

/// The page for `dir`, given what was found there.
pub fn empty_of(dir: &Path, found: &Detected) -> Empty {
    let shown = dir.display().to_string();
    let name = dir
        .file_name()
        .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
    let counts = found.counts();
    let ways = EMPTY_CHOICES
        .iter()
        .zip(["init", "recipes", "empty"])
        .enumerate()
        .map(|(i, (c, action))| {
            let off = i == 0 && counts.is_empty();
            Way {
                n: i + 1,
                action,
                title: c.title,
                what: if off { EMPTY_NOTHING_FOUND } else { c.what },
                off,
            }
        })
        .collect();
    Empty {
        title: format!(
            "No doze.hcl in {} yet.",
            words::tilde(&shown, words::home().as_deref())
        ),
        found: if counts.is_empty() {
            String::new()
        } else {
            format!("found {} · nothing was started", counts.join(", "))
        },
        note: "In a terminal, doze init does the first of these.".into(),
        items: found.items(),
        ways,
        name,
        dir: shown,
    }
}

/// A folder that is there with no doze.hcl in it.
pub fn no_config(dir: &Path) -> bool {
    dir.is_dir() && !dir.join("doze.hcl").exists()
}

/// Sets `dir` up the way chosen (`init`, `empty`), records it stopped under the CLI's doze home, and
/// says what was done; or says why not.
pub fn setup(cli: &Cli, dir: &Path, way: &str) -> Result<String, String> {
    let shown = words::tilde(&dir.display().to_string(), words::home().as_deref()).into_owned();
    let failed = |e: String| format!("setting up {shown} failed: {e}");
    match way {
        "init" => {
            let ran = cli.run(dir, &["init".to_owned()]);
            if !ran.ok {
                let last = ran
                    .printed
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("it failed");
                return Err(failed(format!("doze init: {}", last.trim())));
            }
        }
        "empty" => {
            let file = dir.join("doze.hcl");
            match doze_os::fs::create_new(&file, starter(dir).as_bytes()) {
                // Written since the page was opened: by hand, or by `doze init`.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && file.is_file() => {
                    record(&cli.home, dir).map_err(|e| failed(e.to_string()))?;
                    return Ok(format!(
                        "there is a doze.hcl in {shown} by now: it stays as it is"
                    ));
                }
                written => written.map_err(|e| failed(e.to_string()))?,
            }
        }
        other => return Err(failed(format!("no way to start called {other:?}"))),
    }
    if !dir.join("doze.hcl").is_file() {
        return Err(failed("no doze.hcl was written".into()));
    }
    record(&cli.home, dir).map_err(|e| failed(e.to_string()))?;
    Ok(match way {
        "init" => format!("wrote doze.hcl from what {shown} says"),
        _ => format!("wrote a starter doze.hcl in {shown} — fill it in, then: doze up"),
    })
}

/// The file with nothing in it, its stack called as the folder is: two projects of one name would share their containers'
/// data.
fn starter(dir: &Path) -> String {
    let name = doze_detect::slug(&stack_name(dir));
    match name.is_empty() {
        true => STARTER_FILE.to_owned(),
        false => STARTER_FILE.replace("\"my-project\"", &doze_detect::quote(&name)),
    }
}

/// The stack's name before its first load: the one its doze.hcl gives, read by the loader's own parser; else its
/// folder's, as the loader names it.
pub fn stack_name(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("doze.hcl"))
        .ok()
        .and_then(|s| doze_config::paths::stack_name(&s))
        .unwrap_or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

/// Records the stack in `dir` under `home`, stopped, as `doze up` records it (schema 1: its doze.hcl and its name); a
/// record that is there already is left as it is, and one that cannot be read is set aside.
pub fn record(home: &Path, dir: &Path) -> std::io::Result<StackKey> {
    let config = dir.join("doze.hcl");
    let key = StackKey::for_config(home, &config);
    if matches!(doze_projects::load(key.dir()), Ok(Some(_))) {
        return Ok(key);
    }
    let name = stack_name(dir);
    // Written whole or not at all: a `doze up` may be reading it.
    doze_projects::update(key.dir(), |p| {
        if p.config.is_empty() {
            p.config = config.to_string_lossy().into_owned();
            p.name = name;
        }
    })
    .map_err(std::io::Error::other)?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::{empty_of, no_config, record, setup};
    use crate::act::detect::{Detected, Found};
    use crate::act::stack::Cli;

    #[test]
    fn nothing_found_greys_the_first_way_out() {
        let dir = tempfile::tempdir().unwrap();
        let e = empty_of(dir.path(), &Detected::default());
        assert!(e.found.is_empty());
        let first = e.ways.first().unwrap();
        assert!(first.off);
        assert_eq!(first.what, "nothing here it recognises; pick another way");
        assert_eq!(
            e.ways.iter().map(|w| w.action).collect::<Vec<_>>(),
            ["init", "recipes", "empty"]
        );
        let found = Detected {
            apps: vec![Found::default()],
            modules: vec![Found::default(), Found::default()],
            ..Detected::default()
        };
        let e = empty_of(dir.path(), &found);
        assert_eq!(e.found, "found 1 app, 2 modules · nothing was started");
        assert!(!e.ways.iter().any(|w| w.off));
        assert!(no_config(dir.path()));
    }

    #[test]
    fn an_empty_file_is_written_and_recorded_stopped() {
        let (within, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = within.path().join("Visits 2");
        std::fs::create_dir(&dir).unwrap();
        let cli = Cli {
            program: "/nonexistent/doze".into(),
            home: home.path().to_path_buf(),
        };
        let said = setup(&cli, &dir, "empty").unwrap();
        assert!(said.starts_with("wrote a starter doze.hcl in "));
        let key = record(home.path(), &dir).unwrap();
        let rec = std::fs::read_to_string(key.record()).unwrap();
        assert!(rec.contains("\"name\":\"visits-2\""), "{rec}");
        // The recipes are a page of the website: nothing here writes one.
        assert!(setup(&cli, &dir, "recipes").is_err());
        let e = setup(&cli, &dir, "init").unwrap_err();
        assert!(e.contains("doze init: could not run"), "{e}");
    }

    /// What `doze up` wrote stays; half a record, as a power cut left them, is replaced.
    #[test]
    fn a_record_is_written_whole_and_a_good_one_is_kept() {
        let (within, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let dir = within.path().join("visits");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("doze.hcl"), "").unwrap();
        let key = record(home.path(), &dir).unwrap();
        doze_projects::update(key.dir(), |p| p.last_set = vec!["db".into()]).unwrap();
        record(home.path(), &dir).unwrap();
        let kept = doze_projects::load(key.dir()).unwrap().unwrap();
        assert_eq!(kept.last_set, ["db"]);
        std::fs::write(key.record(), "{\"schema\":1,\"conf").unwrap();
        record(home.path(), &dir).unwrap();
        let again = doze_projects::load(key.dir()).unwrap().unwrap();
        assert_eq!(again.name, "visits");
        assert!(again.config.ends_with("doze.hcl"));
    }

    /// The page may be open for as long as it takes to write the file in an editor.
    #[test]
    fn a_file_written_since_the_page_was_opened_is_kept() {
        let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let cli = Cli {
            program: "/nonexistent/doze".into(),
            home: home.path().to_path_buf(),
        };
        let file = dir.path().join("doze.hcl");
        std::fs::write(&file, "stack = \"mine\"\n").unwrap();
        let said = setup(&cli, dir.path(), "empty").unwrap();
        assert!(said.ends_with("it stays as it is"), "{said}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "stack = \"mine\"\n"
        );
        let key = record(home.path(), dir.path()).unwrap();
        let rec = std::fs::read_to_string(key.record()).unwrap();
        assert!(rec.contains("\"name\":\"mine\""), "{rec}");
    }

    /// The address is in words of doze-display, which knows no other crate.
    #[test]
    fn the_recipes_are_at_the_one_address() {
        assert!(doze_display::STARTER_FILE.contains(doze_config::kinds::RECIPES));
    }
}
