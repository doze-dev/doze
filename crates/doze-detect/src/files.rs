//! A Makefile's preparing targets, `.env`, and the small helpers the readers share.

use crate::{App, Found, Task};
use doze_order::Order;
use std::path::{Path, PathBuf};

/// The Makefile targets that read as preparing something.
const TASK_TARGETS: &[&str] = &[
    "migrate",
    "migrate-up",
    "db-migrate",
    "migrations",
    "seed",
    "db-seed",
    "setup",
    "bootstrap",
    "generate",
    "codegen",
];

/// The largest file read whole: a Compose file, a Makefile, a list of packages.
const MAX_FILE: u64 = 1 << 20;

/// A folder's entries by name, `(name, path)`; nothing when it cannot be read.
pub(crate) fn read_dir_sorted(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect()
        })
        .unwrap_or_default();
    v.order();
    v
}

/// A file's text, any byte that is not UTF-8 replaced (Go reads bytes: a Latin-1 comment must not hide a Makefile).
pub(crate) fn read_text(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// A folder that is the project's own: a real directory, never a link to one (Go's `DirEntry.IsDir`), so a link to
/// a home folder or a sibling project is not read.
pub(crate) fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

pub(crate) fn exists(dir: &Path, name: &str) -> bool {
    dir.join(name).exists()
}

pub(crate) fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_FILE)
        .then(|| read_text(path))
        .flatten()
}

/// A name as a block label: lower case, every other character a dash, no dash at either end (Go's `slug`).
pub fn slug(s: &str) -> String {
    let out: String = s
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    out.trim_matches('-').to_owned()
}

/// The preparing targets a Makefile names, in the file's order.
// fuzz:parser fuzz_project_files
pub fn make_targets(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let mut chars = name.chars();
            let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            let follows = rest.is_empty() || rest.starts_with(char::is_whitespace);
            (ok && follows).then(|| name.to_owned())
        })
        .collect()
}

pub(crate) fn makefile(dir: &Path) -> Vec<Task> {
    for file in ["Makefile", "makefile", "GNUmakefile"] {
        let Some(text) = read_small(&dir.join(file)) else {
            continue;
        };
        return make_targets(&text)
            .into_iter()
            .filter(|t| TASK_TARGETS.contains(&t.as_str()))
            .map(|t| Task {
                name: slug(&t),
                run: format!("make {t}"),
                manual: t.contains("seed"),
                why: format!("{file} has a {t} target"),
            })
            .collect();
    }
    Vec::new()
}

/// `PORT` in `.env` is where the person has the app: the one that reads it is fronted there. With one app that is the one,
/// also where only its framework reads it.
pub(crate) fn port_in_env(dir: &Path, apps: &mut [App]) {
    let text = read_small(&dir.join(".env")).unwrap_or_default();
    let vars = doze_os::dotenv::parse(&text);
    let port = vars.get("PORT").and_then(|p| p.trim().parse::<u16>().ok());
    let Some(port) = port.filter(|p| *p > 0) else {
        return;
    };
    let its = match apps {
        [one] if one.fixed_port == 0 => Some(one),
        all => all.iter_mut().find(|a| a.reads_port),
    };
    if let Some(app) = its {
        (app.port, app.port_from, app.reads_port) = (port, "PORT in .env", true);
    }
}

pub(crate) fn env_files(dir: &Path, found: &mut Found) {
    if exists(dir, ".env") {
        found.env_file = Some(".env".into());
    } else if exists(dir, ".env.example") {
        found
            .notes
            .push(".env.example lists variables; copy it to .env and the apps will read it".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_a_name_then_a_colon_then_space_or_nothing() {
        assert_eq!(
            make_targets("build:\n\tgo build\nmigrate: deps\nx := 1\n.PHONY: seed\nseed:\n"),
            ["build", "migrate", "seed"]
        );
    }

    #[test]
    fn slugs_are_go_s() {
        assert_eq!(slug("My_App 2!"), "my-app-2");
        assert_eq!(slug("--"), "");
    }
}
