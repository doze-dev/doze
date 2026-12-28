//! What a project needs, read from its files (`doze init`, Go's `internal/detect`): the programs it runs, the
//! modules and containers they talk to, the one-off commands that prepare them. It reads go.mod and the imports and
//! environment variables of Go main packages, package.json, the packages of a Python or Rust project, a Compose file, a
//! Makefile and `.env`, and starts nothing.
//!
//! Every finding carries the reason it was found, which `doze init` writes above its block, so the person can see why
//! it is there and delete it when the guess is wrong (CLI proposal F6: never invented).
//!
//! **What answers a sign.** A database, a cache or another well-known image is a `container` block, from the table in
//! [`recipes`]. A module is known only from what it declares ([`Declared`], from the registry's `meta.yaml`): which
//! packages, images and variables mean it, its usual block name, port and version. The table is asked first, and a
//! module whose image it knows is not asked at all. An image neither knows is a `container` block all the same, with
//! what the Compose file says of it (compose.rs).

mod compose;
mod container;
mod expr;
mod files;
mod free;
mod go;
mod image;
mod node;
mod packages;
pub mod recipes;
mod render;
mod yaml;

pub use compose::{Draft, compose_blocks};
pub use container::{Container, SidePort};
pub use files::{make_targets, slug};
pub use free::free_name;
pub use go::requires;
pub use image::Image;
pub use packages::{requirements, toml_dependencies};
pub use render::{drafts, quote, render_module, scaffold, wiring};

use compose::{Around, Names, Taken};
use doze_module_proto::msg::hints::{Detect, ModuleHints};
use recipes::{Attr, RECIPES, Recipe};
use std::collections::BTreeMap;
use std::path::Path;

/// What one module declares, as `doze init` uses it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
    /// The module type (`valkey`).
    pub module: String,
    /// The name a new block of it gets (`cache`).
    pub label: String,
    /// Its usual port; 0 when it declares none.
    pub port: u16,
    /// The engine version written for a new block; empty writes none (lint then asks for it).
    pub version: String,
    /// What it is (`database`, `cache`): an app reading a database waits for the project's migration task.
    pub category: String,
    /// How a project shows it uses the module.
    pub detect: Detect,
    /// What it is, in a line (`init --wizard` offers it with this).
    pub about: String,
    /// The variables its own command line client is given: of several an app might read, one the maker's own tools
    /// read is the one to suggest.
    pub client_env: Vec<String>,
}

/// What this machine's copy of a module's declaration says of recognising it. Its port and version are not in it.
impl From<ModuleHints> for Declared {
    fn from(h: ModuleHints) -> Declared {
        Declared {
            module: h.module,
            label: h.label,
            detect: h.detect.unwrap_or_default(),
            client_env: h
                .client
                .map(|c| c.env.into_keys().collect())
                .unwrap_or_default(),
            ..Declared::default()
        }
    }
}

/// What a folder suggests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The stack's name, from the folder's.
    pub stack: String,
    pub apps: Vec<App>,
    pub modules: Vec<Module>,
    pub containers: Vec<Container>,
    pub tasks: Vec<Task>,
    /// `.env` when one sits in the folder.
    pub env_file: Option<String>,
    /// What a Compose file has that got no block, and why.
    pub left_out: Vec<String>,
    /// Its services that run this project's code, as apps to finish.
    pub drafts: Vec<Draft>,
    /// Things worth saying that no block carries.
    pub notes: Vec<String>,
}

impl Found {
    /// Whether nothing was found that gets a block.
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
            && self.modules.is_empty()
            && self.containers.is_empty()
            && self.tasks.is_empty()
    }
}

/// A program the project runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub run: String,
    /// Where doze listens for it; 0 when none was found.
    pub port: u16,
    /// Where `port` was found, when it was not in the code of a Go program; empty: not said.
    pub port_from: &'static str,
    /// The code reads `$PORT`: it expects to be told where to listen.
    pub reads_port: bool,
    /// The port that the code listens on whatever it is told; 0 when none was found.
    pub fixed_port: u16,
    pub why: String,
    /// The environment variables its code reads that something found answers.
    pub uses: Vec<Use>,
}

/// One variable an app reads, and what answers it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Use {
    pub env: String,
    /// The module type, or the protocol of the container, that answers it.
    pub kind: String,
    /// `url`, `address` or `host`.
    pub attr: String,
}

/// A module the project talks to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Module {
    pub module: String,
    /// The block's name.
    pub name: String,
    pub port: u16,
    pub version: String,
    pub why: String,
    /// The module declares itself a database.
    pub database: bool,
}

/// A command that prepares something.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub run: String,
    /// Run only when asked (a seed).
    pub manual: bool,
    pub why: String,
}

/// What an app that reads `DATABASE_URL` needs until the whole project has been read: any database.
const ANY_DATABASE: &str = "database";

/// The protocols that are databases an app names with `DATABASE_URL`, the likeliest first.
const DATABASES: [&str; 3] = ["postgres", "mysql", "mongodb"];

/// The modules that stand for something no recipe does: a module the table has containers for is left out, as two
/// answers for one sign would be two databases; so is one doze.hcl refuses, whatever the registry still lists.
pub fn beside_recipes(declared: &[Declared]) -> Vec<&Declared> {
    let known = |i: &String| recipes::for_image(i).is_some();
    declared
        .iter()
        .filter(|d| doze_config::kinds::runs_as(&d.module).is_none())
        .filter(|d| recipes::recipe(&d.module).is_none() && !d.detect.images.iter().any(known))
        .collect()
}

/// A scan in progress: what the modules declare, and what has been found so far, each with the first reason it was
/// found for.
struct Scan<'a> {
    declared: Vec<&'a Declared>,
    modules: BTreeMap<String, Module>,
    /// The protocols the project's code speaks.
    needs: BTreeMap<&'static str, String>,
}

impl<'a> Scan<'a> {
    fn new(declared: &'a [Declared]) -> Scan<'a> {
        Scan {
            declared: beside_recipes(declared),
            modules: BTreeMap::new(),
            needs: BTreeMap::new(),
        }
    }

    fn need(&mut self, r: &Recipe, why: String) {
        self.needs.entry(r.speaks).or_insert(why);
    }

    fn add_module(&mut self, d: &Declared, why: String) {
        self.modules
            .entry(d.module.clone())
            .or_insert_with(|| Module {
                module: d.module.clone(),
                name: if d.label.is_empty() {
                    d.module.clone()
                } else {
                    d.label.clone()
                },
                port: d.port,
                version: d.version.clone(),
                why,
                database: d.category == "database",
            });
    }

    /// The packages a project depends on: each recipe, else each module, one of them means. Go's are matched by the
    /// start of their paths (go.mod's requirements, or a main package's imports).
    fn note_packages(&mut self, kind: &str, packages: &[String], why: &str) {
        let first = |wanted: &[&str]| {
            wanted.iter().find_map(|w| {
                packages
                    .iter()
                    .find(|p| *p == w || kind == "go" && p.starts_with(w))
            })
        };
        for r in RECIPES {
            let wanted = match kind {
                "go" => r.go,
                "npm" => r.npm,
                "pypi" => r.pypi,
                _ => r.cargo,
            };
            if let Some(p) = first(wanted) {
                self.need(r, format!("{why} {p}"));
            }
        }
        for d in self.declared.clone() {
            let wanted = d.detect.packages.get(kind);
            let wanted: Vec<&str> = wanted.into_iter().flatten().map(String::as_str).collect();
            if let Some(p) = first(&wanted) {
                self.add_module(d, format!("{why} {p}"));
            }
        }
    }

    /// The variables an app reads that something answers, noting what does when the variable is the only sign of it.
    fn uses(&mut self, envs: &[String]) -> Vec<Use> {
        let mut out = Vec::new();
        for e in envs {
            let why = format!("the code reads {e}");
            let mut answer = |kind: &str, attr: &str| {
                out.push(Use {
                    env: e.clone(),
                    kind: kind.to_owned(),
                    attr: attr.to_owned(),
                });
            };
            if e == "DATABASE_URL" {
                self.needs.entry(ANY_DATABASE).or_insert(why);
                answer(ANY_DATABASE, Attr::Url.word());
                continue;
            }
            let known = RECIPES
                .iter()
                .find_map(|r| Some((r, r.vars.iter().find(|(v, _)| v == e)?.1)));
            if let Some((r, attr)) = known {
                self.need(r, why);
                answer(r.speaks, attr.word());
                continue;
            }
            for d in self.declared.clone() {
                if let Some(attr) = d.detect.env.get(e) {
                    self.add_module(d, why.clone());
                    answer(&d.module, attr);
                }
            }
        }
        out
    }

    /// Which database `DATABASE_URL` names: the one `.env` (or its example) writes, the one the project has or
    /// speaks to, else Postgres. `None` for one that is no server (`file:dev.db`).
    fn database(&self, dir: &Path, containers: &[Container]) -> Option<&'static str> {
        for file in [".env", ".env.example"] {
            let text = files::read_small(&dir.join(file)).unwrap_or_default();
            let vars = doze_os::dotenv::parse(&text);
            let Some((scheme, _)) = vars.get("DATABASE_URL").and_then(|v| v.split_once(':')) else {
                continue;
            };
            match scheme.split('+').next().unwrap_or(scheme) {
                "postgres" | "postgresql" => return Some("postgres"),
                "mysql" | "mariadb" => return Some("mysql"),
                "mongodb" => return Some("mongodb"),
                "file" | "sqlite" | "sqlite3" => return None,
                _ => {}
            }
        }
        let has = |p: &&str| containers.iter().any(|c| c.enabled && c.speaks == *p);
        let speaks = |p: &&str| self.needs.contains_key(*p);
        let first = |wanted: &dyn Fn(&&str) -> bool| DATABASES.iter().find(|p| wanted(p));
        let found = first(&|p| has(p) && speaks(p))
            .or_else(|| first(&speaks))
            .or_else(|| first(&has));
        Some(found.copied().unwrap_or("postgres"))
    }
}

/// The Compose file's blocks, then a new one for each protocol the code speaks that none of them answers.
fn containers(s: &mut Scan<'_>, dir: &Path, found: &mut Found) {
    let (mut names, mut taken) = (Names::default(), Taken::default());
    let apps: Vec<String> = found.apps.iter().map(|a| a.name.clone()).collect();
    for name in apps.iter().chain(found.tasks.iter().map(|t| &t.name)) {
        names.hold(name);
    }
    for port in found.apps.iter().flat_map(|a| [a.port, a.fixed_port]) {
        taken.hold(port);
    }
    for m in s.modules.values_mut() {
        m.name = names.take(&m.name);
        taken.hold(m.port);
    }
    let read = compose::read(
        dir,
        Around {
            apps: &apps,
            names: &mut names,
            taken: &mut taken,
            module: &mut |image, why, names, taken| {
                let d = *s
                    .declared
                    .iter()
                    .find(|d| d.detect.images.iter().any(|i| i == image))?;
                if !s.modules.contains_key(&d.module) {
                    s.add_module(d, why);
                    let m = s.modules.get_mut(&d.module)?;
                    m.name = names.take(&m.name);
                    taken.hold(m.port);
                }
                s.modules.get(&d.module).map(|m| (m.name.clone(), m.port))
            },
        },
    );
    found.containers = read.containers;
    (found.left_out, found.drafts) = (read.left_out, read.drafts);
    name_the_database(s, dir, found);
    for r in RECIPES {
        let Some(why) = s.needs.remove(r.speaks) else {
            continue;
        };
        let answers = |c: &Container| c.enabled && c.speaks == r.speaks;
        if found.containers.iter().any(answers) {
            continue;
        }
        let mut c = Container::fresh(r, &names.take(r.label), r.image);
        let port = taken.take(c.port);
        if port != c.port {
            c.host_port = port;
            c.remarks.push(format!(
                "on this machine it is {port}, not {}: another block has it",
                c.port
            ));
        }
        c.why = why;
        if let Some(near) = found.containers.iter().find(|c| resembles(c, r)) {
            c.remarks.push(format!(
                "container.{} may be one already, in an image doze does not know: this one is new and empty; to use that one, point the apps at it and take this out",
                near.name
            ));
        }
        found.containers.push(c);
    }
}

/// Whether `c`, whose image no recipe knows, looks like what `r` sets up: by its port, or by its image's name when
/// its port says nothing else.
fn resembles(c: &Container, r: &Recipe) -> bool {
    let image = c.image.hcl();
    let image = Image::read(&image).name.to_lowercase();
    let named = [r.name, r.speaks].iter().any(|n| image.contains(n));
    c.enabled && c.speaks.is_empty() && (c.port == r.port || named && c.port == 0)
}

/// Says which database the apps that read `DATABASE_URL` need, now that all there is has been found.
fn name_the_database(s: &mut Scan<'_>, dir: &Path, found: &mut Found) {
    let Some(why) = s.needs.remove(ANY_DATABASE) else {
        return;
    };
    let kind = s.database(dir, &found.containers);
    for a in &mut found.apps {
        a.uses.retain_mut(|u| {
            if u.kind == ANY_DATABASE {
                u.kind = kind.unwrap_or_default().to_owned();
            }
            !u.kind.is_empty()
        });
    }
    if let Some(kind) = kind {
        s.needs.entry(kind).or_insert(why);
    }
}

/// Reads `dir` against the recipes and what the modules in `declared` say they are recognised by. Modules come out in
/// `declared`'s order, containers in the Compose file's, then the table's.
pub fn scan(dir: &Path, declared: &[Declared]) -> Found {
    // The folder's own name (`..` resolved, as Go's `filepath.Abs` cleans it): the stack and a root app are named after it.
    let abs = dir
        .canonicalize()
        .or_else(|_| std::path::absolute(dir))
        .unwrap_or_else(|_| dir.to_path_buf());
    let mut found = Found {
        stack: slug(
            &abs.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default(),
        ),
        ..Found::default()
    };
    let mut s = Scan::new(declared);
    go::scan(&mut s, dir, &abs, &mut found.apps);
    node::scan(&mut s, dir, &mut found.apps);
    files::port_in_env(dir, &mut found.apps);
    packages::scan(&mut s, dir);
    found.tasks = files::makefile(dir);
    containers(&mut s, dir, &mut found);
    files::env_files(dir, &mut found);
    found.modules = declared
        .iter()
        .filter_map(|d| s.modules.remove(&d.module))
        .collect();
    found
}
