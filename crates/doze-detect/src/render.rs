//! The blocks `doze init` and `doze add` write, as Go's detector renders them, laid out by doze-hcl's formatter (Go
//! passes the scaffold through `hclwrite.Format`).

use crate::recipes::{self, Attr};
use crate::{Declared, Found};
use doze_order::{Distinct, Order};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// A string as an HCL literal: Go's `%q` where that is valid HCL, `\u` escapes for other control characters, and
/// `${` / `%{` doubled so a command line is never read as a template.
pub fn quote(s: &str) -> String {
    format!("\"{}\"", escape(s))
}

/// What stands between the quotes of [`quote`].
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '$' | '%' if chars.peek() == Some(&'{') => {
                out.push(c);
                out.push(c);
            }
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// A version as written: a bare number when it is a whole one (`version = 9`), else quoted (`version = "2.7"`). The
/// config refuses a bare fraction (`version = 2.7`, DZ0308): a number drops trailing zeros, so 10.10 would read as 10.1.
fn version_literal(v: &str) -> String {
    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
        v.to_owned()
    } else {
        quote(v)
    }
}

/// A module block (Go's `moduleBlock`).
pub fn render_module(module: &str, name: &str, version: &str, port: u16) -> String {
    let mut b = format!("module {module} {} {{\n", quote(name));
    if !version.is_empty() {
        let _ = writeln!(b, "  version = {}", version_literal(version));
    }
    if port > 0 {
        let _ = writeln!(b, "  port    = {port}");
    }
    b.push('}');
    b
}

const DOWNLOAD_NOTE: &str =
    "  # fetched once, pinned in doze.lock by its checksum, and run from the archive\n";

/// A `service` block that runs the program of `kind`'s recipe from the PATH; `None` when doze knows no `run` line for
/// it.
pub fn installed_block(name: &str, kind: &str, port: u16) -> Option<String> {
    let r = recipes::recipe(kind).filter(|r| !r.run.is_empty())?;
    let mut b = format!("service {} {{\n  run  = {}\n", quote(name), quote(r.run));
    if port > 0 {
        let _ = writeln!(b, "  port = {port}");
    }
    b.push('}');
    Some(b)
}

/// A `service` that is fetched, its address left for the person to fill in (Go's `DownloadBlock`).
pub fn download_block(name: &str, kind: &str, port: u16) -> String {
    let mut b = format!("service {} {{\n{DOWNLOAD_NOTE}", quote(name));
    let _ = writeln!(
        b,
        "  download = \"https://example.com/{kind}-darwin-arm64.tar.gz\" # fill this in"
    );
    let _ = writeln!(
        b,
        "  run      = {}",
        quote(&format!("./{kind} --port $PORT"))
    );
    if port > 0 {
        let _ = writeln!(b, "  port     = {port}");
    }
    b.push('}');
    b
}

/// How an app conventionally reads a module, from the variables the module declares: one that wants a URL and that
/// its own client reads too (the AWS tools read `AWS_ENDPOINT_URL`; `AWS_ENDPOINT` is only some projects' habit), else
/// the first that wants a URL, else the first that wants an address (by name). A module that declares no variable has
/// no wiring line.
pub fn wiring(d: &Declared) -> Option<(String, String)> {
    let env = &d.detect.env;
    let url = |(_, a): &(&String, &String)| *a == "url";
    env.iter()
        .find(|e| url(e) && d.client_env.contains(e.0))
        .or_else(|| env.iter().find(url))
        .or_else(|| env.iter().next())
        .map(|(e, a)| (e.clone(), a.clone()))
}

/// The doze.hcl for what was found: the stack, each module, container and task with the reason it was found, what has
/// no block and why, then each app with its port and its environment wired to what it reads. Laid out as hclwrite
/// lays it out.
pub fn scaffold(f: &Found) -> String {
    let mut b = format!("stack = {}\n", quote(&f.stack));
    for m in &f.modules {
        let _ = write!(
            b,
            "\n# {}\n{}\n",
            m.why,
            render_module(&m.module, &m.name, &m.version, m.port)
        );
    }
    for c in &f.containers {
        let _ = write!(b, "\n# {}\n{}\n", c.why, c.render(true));
    }
    if !f.left_out.is_empty() {
        b.push('\n');
        for line in &f.left_out {
            let _ = writeln!(b, "# {line}");
        }
    }
    b.push_str(&drafts(f));
    for t in &f.tasks {
        let _ = write!(
            b,
            "\n# {}\ntask {} {{\n  run = {}\n",
            t.why,
            quote(&t.name),
            quote(&t.run)
        );
        if t.manual {
            b.push_str("  manual = true\n");
        }
        if fills(&t.name) {
            environment(databases(f), &mut b);
        }
        b.push_str("}\n");
    }
    apps(f, &mut b);
    String::from_utf8_lossy(&doze_hcl::fmt::format(b.as_bytes())).into_owned()
}

/// The apps to finish, as comments.
pub fn drafts(f: &Found) -> String {
    let mut b = String::new();
    for d in &f.drafts {
        let _ = writeln!(b, "\n# {}\n#", d.why);
        for line in d.block.lines() {
            let gap = if line.is_empty() { "" } else { " " };
            let _ = writeln!(b, "#{gap}{line}");
        }
    }
    b
}

/// The names of the tasks that change a database's tables, which an app that reads it waits for.
const MIGRATIONS: [&str; 4] = ["migrate", "migrate-up", "db-migrate", "migrations"];

/// Whether the task `name` works on the project's database, by what projects call one.
fn fills(name: &str) -> bool {
    MIGRATIONS.contains(&name) || name.contains("seed")
}

fn is_database(f: &Found, u: &crate::Use) -> bool {
    f.modules.iter().any(|m| m.module == u.kind && m.database)
        || answer(f, u).is_some_and(|c| c.database)
}

/// How the project reads its databases: as its apps do, else each at the usual variable. A reference to one is also what
/// starts it first and waits until it is ready.
fn databases(f: &Found) -> Vec<String> {
    let uses = f.apps.iter().flat_map(|a| &a.uses);
    let read: Vec<String> = uses
        .filter(|u| is_database(f, u))
        .map(|u| env_line(f, u))
        .collect();
    if !read.is_empty() {
        return read;
    }
    let mut own = f.containers.iter().filter(|c| c.enabled && c.database);
    let first = own.find(|c| c.port > 0 && c.has_url());
    first
        .map(|c| format!("    DATABASE_URL = container.{}.url", c.name))
        .into_iter()
        .collect()
}

/// The `env` of a block, each line once.
fn environment(mut lines: Vec<String>, b: &mut String) {
    lines.order();
    lines.dedup();
    if !lines.is_empty() {
        let _ = write!(b, "\n  env = {{\n{}\n  }}\n", lines.join("\n"));
    }
}

fn apps(f: &Found, b: &mut String) {
    let fronted = f.containers.iter();
    let fronted = fronted.flat_map(|c| c.fronted_beside().chain([c.fronted()]));
    let mut used: BTreeSet<u16> = f.apps.iter().map(|a| a.port).chain(fronted).distinct();
    let mut next = 8080u16;
    let migrations: Vec<&str> = MIGRATIONS
        .into_iter()
        .filter(|n| f.tasks.iter().any(|t| t.name == *n))
        .collect();
    for a in &f.apps {
        let _ = write!(
            b,
            "\n# {}\napp {} {{\n  run = {}\n",
            a.why,
            quote(&a.name),
            quote(&a.run)
        );
        let mut port = a.port;
        if port == 0 && a.reads_port {
            while used.contains(&next) {
                next = next.saturating_add(1);
            }
            port = next;
            used.insert(port);
            b.push_str("  # it reads $PORT, so it is given a port — change it if you like\n");
        }
        if port > 0 {
            let _ = writeln!(b, "  port = {port}");
        }
        if let Some(env) = &f.env_file {
            let _ = writeln!(b, "  env_file = {}", quote(env));
        }
        environment(a.uses.iter().map(|u| env_line(f, u)).collect(), b);
        // An app that reads a database waits for the project's migration.
        let reads_db = a.uses.iter().any(|u| is_database(f, u));
        if reads_db && !migrations.is_empty() {
            let refs: Vec<String> = migrations.iter().map(|n| format!("task.{n}")).collect();
            let _ = write!(b, "\n  after = [{}]\n", refs.join(", "));
        }
        b.push_str("}\n");
    }
}

/// The container that answers what an app reads.
fn answer<'f>(f: &'f Found, u: &crate::Use) -> Option<&'f crate::Container> {
    f.containers
        .iter()
        .find(|c| c.enabled && c.port > 0 && c.speaks == u.kind)
}

fn env_line(f: &Found, u: &crate::Use) -> String {
    if let Some(m) = f.modules.iter().find(|m| m.module == u.kind) {
        return format!("    {} = module.{}.{}", u.env, m.name, u.attr);
    }
    match answer(f, u) {
        Some(c) if u.attr != Attr::Url.word() || c.has_url() => {
            format!("    {} = container.{}.{}", u.env, c.name, u.attr)
        }
        Some(c) => format!(
            "    # {} = container.{}.url, once that block writes its url",
            u.env, c.name
        ),
        None => format!("    # {}: nothing here answers it", u.env),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_is_go_s_and_never_a_template() {
        assert_eq!(quote("go run ./cmd/api"), "\"go run ./cmd/api\"");
        assert_eq!(
            quote("a \"b\" \\ ${X} %{if}"),
            "\"a \\\"b\\\" \\\\ $${X} %%{if}\""
        );
        assert_eq!(quote("\u{7}"), "\"\\u0007\"");
    }

    #[test]
    fn a_module_block_is_go_s() {
        assert_eq!(
            render_module("kafka", "events", "4", 9092),
            "module kafka \"events\" {\n  version = 4\n  port    = 9092\n}"
        );
        assert_eq!(
            render_module("aws", "cloud", "", 4566),
            "module aws \"cloud\" {\n  port    = 4566\n}"
        );
    }

    #[test]
    fn only_a_whole_number_version_is_written_bare() {
        // A bare fraction is refused by the config (DZ0308): 10.10 would read as 10.1.
        assert_eq!(version_literal("16"), "16");
        assert_eq!(version_literal("11.4"), "\"11.4\"");
        assert_eq!(version_literal("10.10"), "\"10.10\"");
        assert_eq!(version_literal("1.2.3"), "\"1.2.3\"");
        assert_eq!(version_literal("latest"), "\"latest\"");
        assert_eq!(
            render_module("memdata", "db", "11.4", 3306),
            "module memdata \"db\" {\n  version = \"11.4\"\n  port    = 3306\n}"
        );
    }
}
