//! The packages a Python or a Rust project depends on, by name: `requirements*.txt`, `pyproject.toml`, `Cargo.toml`.
//! They say which databases the project talks to; how to run the project itself is not guessed from them.

use crate::Scan;
use crate::files::{read_dir_sorted, read_small};
use std::path::Path;

/// A package's name at the start of `s` (`psycopg[binary]>=3` is `psycopg`), as the package indexes compare them.
fn name(s: &str) -> Option<String> {
    let s = s.trim();
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(s.len());
    s.get(..end)
        .filter(|n| !n.is_empty())
        .map(|n| n.to_lowercase().replace(['_', '.'], "-"))
}

/// The names in a `requirements.txt`: one a line, options (`-r other.txt`) and comments aside.
// fuzz:parser fuzz_project_files
pub fn requirements(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with(['-', '#']))
        .filter_map(name)
        .collect()
}

/// The names in the dependency tables of a `pyproject.toml` or a `Cargo.toml`: the keys of a table called
/// `…dependencies`, a table of one package's own (`[dependencies.redis]`), and the strings of a list called
/// `dependencies`.
// fuzz:parser fuzz_project_files
pub fn toml_dependencies(text: &str) -> Vec<String> {
    let (mut out, mut table, mut list) = (Vec::new(), false, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').filter(|_| !list) {
            let header = header
                .trim_start_matches('[')
                .split(']')
                .next()
                .unwrap_or_default();
            table = header.ends_with("dependencies");
            if let Some((_, package)) = header.split_once("dependencies.") {
                out.extend(name(package));
            }
            continue;
        }
        let mut rest = line;
        if !list && let Some((key, value)) = line.split_once('=') {
            if table {
                out.extend(name(key.trim().trim_matches('"')));
            }
            list = key.trim() == "dependencies" && value.trim_start().starts_with('[');
            rest = value;
        }
        if list {
            out.extend(rest.split('"').skip(1).step_by(2).filter_map(name));
            list = !rest.trim_end().trim_end_matches(',').ends_with(']');
        }
    }
    out
}

pub(crate) fn scan(s: &mut Scan<'_>, dir: &Path) {
    let requirement_files = read_dir_sorted(dir)
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| n.starts_with("requirements") && n.ends_with(".txt"));
    for file in requirement_files {
        if let Some(text) = read_small(&dir.join(&file)) {
            s.note_packages("pypi", &requirements(&text), &format!("{file} names"));
        }
    }
    for (file, kind) in [("pyproject.toml", "pypi"), ("Cargo.toml", "cargo")] {
        if let Some(text) = read_small(&dir.join(file)) {
            let packages = toml_dependencies(&text);
            s.note_packages(kind, &packages, &format!("{file} depends on"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_a_requirements_file() {
        let t = "# database\npsycopg[binary]>=3.1\n-r base.txt\nPyMySQL==1.1\n\nredis\n";
        assert_eq!(requirements(t), ["psycopg", "pymysql", "redis"]);
    }

    #[test]
    fn names_of_toml_dependencies() {
        let py = "[project]\nname = \"redis\"\ndependencies = [\n  \"asyncpg>=0.29\", \"motor\",\n]\nversion = \"1\"\n[tool.poetry.dependencies]\npsycopg2 = \"^2\"\n[tool.x]\npymongo = 1\n";
        assert_eq!(toml_dependencies(py), ["asyncpg", "motor", "psycopg2"]);
        let rs = "[package]\nname = \"mysql\"\n[dependencies]\ntokio-postgres = \"0.7\"\n[dev-dependencies.redis]\nversion = \"1\"\n[features]\nmongodb = []\n";
        assert_eq!(toml_dependencies(rs), ["tokio-postgres", "redis"]);
    }
}
