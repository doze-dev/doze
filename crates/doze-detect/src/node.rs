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

/// What the code falls back to without `$PORT`: `process.env.PORT || 3000`, `PORT = "3000"`.
static FALLBACK: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r#"\bPORT["'`\])]*\s*(?:\|\||\?\?|=)\s*["'`]?([0-9]{2,5})\b"#));
/// `app.listen(3000`, and `const PORT = 3000`, which is listened on by name.
static LISTENS: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"(?:\.listen\(\s*|\b(?i:port)\s*[=:]\s*)([0-9]{2,5})\b"));
/// Frameworks whose own command reads `$PORT`, and listens on 3000 without.
const READ_PORT: [&str; 4] = ["next", "nuxt", "nuxi", "react-scripts"];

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
    let command = scripts
        .and_then(|m| m.get(script)?.as_str())
        .unwrap_or_default();
    let framework = command.split_whitespace().any(|w| READ_PORT.contains(&w));
    let given = port_given(command);
    let reads = framework || envs.iter().any(|e| e == "PORT");
    let reads_port = match given {
        Some(Given::At(_)) => false,
        Some(Given::Variable) => true,
        None => reads,
    };
    let (port, port_from, fixed_port) = match reads_port {
        // What the script says goes over what the code does.
        false if let Some(Given::At(port)) = given => (0, "", port),
        true => match port_in(&FALLBACK, &text) {
            0 if framework => (3000, "where it is without doze", 0),
            0 => (0, "", 0),
            port => (port, "where the code listens without $PORT", 0),
        },
        false => (0, "", port_in(&LISTENS, &text)),
    };
    apps.push(App {
        name: if name.is_empty() { "web".into() } else { name },
        run: format!("{} run {script}", package_manager(dir)),
        why: format!("package.json has a {script} script"),
        port,
        port_from,
        fixed_port,
        reads_port,
        uses: s.uses(&envs),
    });
}

/// The port that a script gives its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Given {
    At(u16),
    /// `-p $PORT`.
    Variable,
}

/// `next dev -p 4000`, `vite --port=4000`, `PORT=4000 node .`: where the program listens, whatever doze gives it.
fn port_given(command: &str) -> Option<Given> {
    let quotes = |c: char| matches!(c, '"' | '\'' | '\\');
    let mut words = command.split_whitespace().map(|w| w.trim_matches(quotes));
    while let Some(word) = words.next() {
        let value = match word {
            "-p" | "--port" => words.next().unwrap_or_default(),
            _ => {
                let glued = ["--port=", "PORT=", "-p"];
                glued
                    .iter()
                    .find_map(|flag| word.strip_prefix(flag))
                    .unwrap_or_default()
            }
        };
        if value.starts_with("$PORT") || value.starts_with("${PORT") {
            return Some(Given::Variable);
        }
        if let Some(port) = value.parse().ok().filter(|p| *p > 0) {
            return Some(Given::At(port));
        }
    }
    None
}

/// The first port that `re` finds in `text`; 0 for none.
fn port_in(re: &LazyLock<Option<Regex>>, text: &str) -> u16 {
    let found = re.as_ref().and_then(|r| r.captures(text));
    found
        .and_then(|c| c.get(1)?.as_str().parse().ok())
        .unwrap_or(0)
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
    fn the_port_is_the_one_the_code_has() {
        for (code, want) in [
            ("app.listen(process.env.PORT || 4000)", 4000),
            ("const port = Number(process.env['PORT']) ?? \"4001\"", 4001),
            ("const { PORT = '3000' } = process.env", 3000),
            ("app.listen(process.env.PORT)", 0),
            ("const REPORT = 3000", 0),
        ] {
            assert_eq!(port_in(&FALLBACK, code), want, "{code}");
        }
        for (code, want) in [
            ("app.listen(3000, () => {})", 3000),
            ("const port = 5000;\napp.listen(port)", 5000),
            ("Bun.serve({ port: 3001, fetch })", 3001),
            ("listen()", 0),
        ] {
            assert_eq!(port_in(&LISTENS, code), want, "{code}");
        }
    }

    #[test]
    fn the_port_that_a_script_gives_is_read() {
        for (script, port) in [
            ("next dev -p 4000", Some(Given::At(4000))),
            ("next dev -p4000", Some(Given::At(4000))),
            ("vite --port 4000 --host", Some(Given::At(4000))),
            ("vite --port=4000", Some(Given::At(4000))),
            ("cross-env PORT=4000 node a.js", Some(Given::At(4000))),
            ("concurrently \"next dev -p 4000\"", Some(Given::At(4000))),
            ("vite --port ${PORT:-3000}", Some(Given::Variable)),
            ("mkdir -p out && vite", None),
            ("docker run -p 8080:80 x && vite", None),
            ("vite --port", None),
            ("tsx -r dotenv/config a.ts", None),
        ] {
            assert_eq!(port_given(script), port, "{script}");
        }
    }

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
