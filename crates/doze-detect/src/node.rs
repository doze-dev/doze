//! Node: package.json's dependencies (each container or module whose npm packages it names), and its `dev`,
//! `start` or `serve` script as an app, with the variables the project's JavaScript and TypeScript read.

use crate::files::{exists, read_dir_sorted, slug};
use crate::go::{GETENV, captures, re};
use crate::{App, Scan};
use doze_order::Order;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

/// `process.env.X`, `process.env["X"]`, and the same of `Bun.env` and `import.meta.env`; `Deno.env.get("X")`.
static READ: LazyLock<Option<Regex>> = LazyLock::new(|| {
    re(
        r#"\b(?:(?:process|Bun|meta)\.env\s*(?:\??\.\s*|(?:\?\.)?\[\s*["'`])|Deno\.env\.get\(\s*["'`])([A-Z][A-Z0-9_]+)"#,
    )
});
/// `const { X, Y: y, Z = "z" } = process.env`: what stands between the braces.
static TAKEN: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\{([^{}]*)\}\s*=\s*(?:process|Bun|import\.meta)\.env\b"));

/// How deep, and how much, of the project's own source is read for variables.
const DEPTH: usize = 4;
const BUDGET: usize = 4 << 20;
const SOURCES: [&str; 7] = [".js", ".ts", ".mjs", ".cjs", ".mts", ".jsx", ".tsx"];

pub(crate) fn scan(s: &mut Scan<'_>, dir: &Path, apps: &mut Vec<App>) {
    let Some(pkg) = std::fs::read(dir.join("package.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .filter(serde_json::Value::is_object)
    else {
        return;
    };
    let deps: Vec<String> = ["dependencies", "devDependencies"]
        .iter()
        .filter_map(|k| pkg.get(k).and_then(|v| v.as_object()))
        .flat_map(|m| m.keys().cloned())
        .collect();
    s.note_packages("npm", &deps, "package.json depends on");
    let scripts = pkg.get("scripts").and_then(|v| v.as_object());
    let Some(script) = ["dev", "start", "serve"]
        .into_iter()
        .find(|k| scripts.is_some_and(|m| m.contains_key(*k)))
    else {
        return;
    };
    let name = slug(pkg.get("name").and_then(|v| v.as_str()).unwrap_or_default());
    let mut text = String::new();
    read_tree(dir, 0, &mut text);
    let envs = variables(&text);
    apps.push(App {
        name: if name.is_empty() { "web".into() } else { name },
        run: format!("{} run {script}", package_manager(dir)),
        why: format!("package.json has a {script} script"),
        reads_port: envs.iter().any(|e| e == "PORT"),
        uses: s.uses(&envs),
        ..App::default()
    });
}

/// The variables the code reads, however it says so.
fn variables(text: &str) -> Vec<String> {
    let mut out = captures(&GETENV, text);
    out.extend(captures(&READ, text));
    for names in captures(&TAKEN, text) {
        let names = names.split(',').map(|n| {
            let end = n.find([':', '=']).unwrap_or(n.len());
            n.get(..end).unwrap_or_default().trim().to_owned()
        });
        out.extend(names.filter(|n| n.starts_with(|c: char| c.is_ascii_uppercase())));
    }
    out.order();
    out.dedup();
    out
}

/// The project's own JavaScript and TypeScript files, to a bounded depth and size, without dependencies, builds or
/// hidden folders.
fn read_tree(dir: &Path, depth: usize, out: &mut String) {
    if depth > DEPTH || out.len() > BUDGET {
        return;
    }
    for (name, path) in read_dir_sorted(dir) {
        if crate::files::real_dir(&path) {
            if !matches!(name.as_str(), "node_modules" | "dist" | "build") && !name.starts_with('.')
            {
                read_tree(&path, depth + 1, out);
            }
            continue;
        }
        if SOURCES.iter().any(|x| name.ends_with(x))
            && let Some(text) = crate::files::read_text(&path)
            && text.len() < 1 << 20
        {
            out.push_str(&text);
            out.push('\n');
        }
    }
}

fn package_manager(dir: &Path) -> &'static str {
    if exists(dir, "bun.lockb") || exists(dir, "bun.lock") {
        "bun"
    } else if exists(dir, "pnpm-lock.yaml") {
        "pnpm"
    } else if exists(dir, "yarn.lock") {
        "yarn"
    } else {
        "npm"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_is_seen_however_javascript_reads_it() {
        for (code, want) in [
            ("new Pool(process.env.DATABASE_URL)", "DATABASE_URL"),
            ("process.env?.REDIS_URL ?? ''", "REDIS_URL"),
            ("process.env['REDIS_URL']", "REDIS_URL"),
            ("process.env[\"REDIS_URL\"]!", "REDIS_URL"),
            ("Bun.env.MONGODB_URI", "MONGODB_URI"),
            ("import.meta.env.API_KEY", "API_KEY"),
            ("Deno.env.get('NATS_URL')", "NATS_URL"),
            ("env(\"DATABASE_URL\")", "DATABASE_URL"),
            (
                "const {\n  PORT = '3000',\n  REDIS_URL: redis,\n} = process.env;",
                "PORT REDIS_URL",
            ),
            ("const { a, ...rest } = process.env", ""),
            ("myprocess.env.NOT_IT; config.env.NOR_THIS", ""),
        ] {
            assert_eq!(variables(code).join(" "), want, "{code}");
        }
    }
}
