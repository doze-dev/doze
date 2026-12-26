//! A Compose file, read for `doze init`: each service that runs an image becomes a `container` block that keeps what
//! the file says of it (compose/service.rs), or a module when a module says it stands for that image. What a block
//! has no word for is said above it and in what `doze init` prints. The file is only read; nothing is started.

use crate::container::Container;
use crate::files::{exists, read_small, slug};
use crate::image::Image;
use crate::recipes::{self, Recipe};
use crate::yaml::{self, Node};
use interpolate::Value;
use links::{Links, Target};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

mod draft;
mod interpolate;
mod links;
mod ports;
mod ready;
mod service;
mod volumes;

use draft::Code;
pub use draft::Draft;
pub(crate) use ports::Taken;

/// The names Compose looks for, in its order.
const FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// A Compose file and the `.env` beside it.
pub(crate) struct File<'n> {
    name: &'n str,
    root: Rc<Node>,
    /// What `.env` sets, as Compose reads it: a value made of others with them in it (`interpolate::settled`).
    dotenv: BTreeMap<String, String>,
    /// The same as it is written there, which is what `env()` gives.
    written: BTreeMap<String, String>,
}

impl<'n> File<'n> {
    fn new(name: &'n str, root: Rc<Node>, env: &str) -> File<'n> {
        let written = doze_os::dotenv::parse(env);
        File {
            name,
            root,
            dotenv: interpolate::settled(&written),
            written,
        }
    }

    /// Whether `env()` in doze.hcl does not find what Compose finds for the variable, so that somebody has to be told:
    /// nothing in the project sets it, or its value in `.env` is made of others.
    fn to_be_told(&self, name: &str, has_default: bool) -> bool {
        match self.written.get(name) {
            Some(value) => self.dotenv.get(name) != Some(value),
            None => !has_default,
        }
    }

    /// The entry `name` of the top-level map `kind` (`volumes`, `secrets`).
    fn top(&self, kind: &str, name: &str) -> Option<&Node> {
        self.root.get(kind)?.get(name)
    }

    fn services(&self) -> Vec<(&str, &Node)> {
        self.root
            .get("services")
            .map(Node::entries)
            .unwrap_or_default()
    }

    /// Whether another service waits for `name` to end: it prepares something, and is not kept running.
    fn ends(&self, name: &str) -> bool {
        let waits = |s: &Node| {
            let how = s
                .get("depends_on")
                .and_then(|d| d.get(name)?.get("condition"));
            how.and_then(Node::text) == Some("service_completed_successfully")
        };
        self.services().iter().any(|(_, s)| waits(s))
    }

    /// How many services keep something in the volume `name`.
    fn uses_of_volume(&self, name: &str) -> usize {
        let names = |v: &Node| match v.text() {
            Some(t) => t.split(':').next() == Some(name),
            None => v.get("source").and_then(Node::text) == Some(name),
        };
        let uses = |s: &Node| {
            s.get("volumes")
                .is_some_and(|v| v.items().into_iter().any(names))
        };
        if name.is_empty() {
            return 0;
        }
        self.services().iter().filter(|(_, s)| uses(s)).count()
    }
}

/// The names blocks have, so that no two have one.
#[derive(Debug, Default)]
pub(crate) struct Names(BTreeSet<String>);

impl Names {
    /// `want` as a block's name (an identifier, so that it can be referred to), numbered when it is taken.
    pub(crate) fn take(&mut self, want: &str) -> String {
        let mut base = slug(want);
        if !base.starts_with(|c: char| c.is_ascii_alphabetic()) {
            base = format!("s-{base}").trim_end_matches('-').to_owned();
        }
        let name = crate::free::free_name(&base, |n| self.0.contains(n));
        self.0.insert(name.clone());
        name
    }

    pub(crate) fn hold(&mut self, name: &str) {
        self.0.insert(name.to_owned());
    }
}

/// What a Compose file came to.
#[derive(Debug, Default)]
pub(crate) struct Read {
    pub(crate) containers: Vec<Container>,
    /// What is said of the file as a whole, and what in it has no block and why.
    pub(crate) left_out: Vec<String>,
    /// The services that run this project's code, as apps to finish.
    pub(crate) drafts: Vec<Draft>,
}

/// The module for an image (its block's name and port), noted with why it is here.
type ModuleFor<'a> = dyn FnMut(&str, String, &mut Names, &mut Taken) -> Option<(String, u16)> + 'a;

/// What is known around the file: the project's programs, and the names and ports that are taken.
pub(crate) struct Around<'a> {
    pub(crate) apps: &'a [String],
    pub(crate) names: &'a mut Names,
    pub(crate) taken: &'a mut Taken,
    pub(crate) module: &'a mut ModuleFor<'a>,
}

/// A service that becomes a container, before its values are read.
struct Planned<'n> {
    name: &'n str,
    node: &'n Node,
    label: String,
    recipe: Option<(&'static Recipe, bool)>,
    /// The image as Compose would read it.
    image: String,
    port: ports::Port,
    enabled: bool,
    /// It runs this project's code, and becomes a draft.
    code: Option<Code>,
}

/// One line, as a comment and a terminal need it.
fn one_line(text: &mut String) {
    if text.contains(char::is_control) {
        *text = text.replace(char::is_control, " ");
    }
}

/// The Compose file of `dir`, when it has one.
pub(crate) fn read(dir: &Path, around: Around<'_>) -> Read {
    for name in FILES {
        if !exists(dir, name) {
            continue;
        }
        let refused = |why: &str| Read {
            left_out: vec![format!("{name} was not used: {why}")],
            ..Read::default()
        };
        let Some(text) = read_small(&dir.join(name)) else {
            return refused("it cannot be read, or is larger than 1 MiB");
        };
        let Some(root) = yaml::read(&text) else {
            return refused("it is not YAML that doze can read");
        };
        let env = read_small(&dir.join(".env")).unwrap_or_default();
        let file = File::new(name, root, &env);
        let mut read = blocks(&file, around);
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        for over in ["yaml", "yml"].map(|x| format!("{stem}.override.{x}")) {
            if exists(dir, &over) {
                read.left_out
                    .push(format!("{over} was not read: doze reads one Compose file"));
            }
        }
        return read;
    }
    Read::default()
}

/// The blocks of a Compose file's text, `env` being its `.env`; `None` when it is not YAML. No module is known.
// fuzz:parser fuzz_project_files
pub fn compose_blocks(text: &str, env: &str) -> Option<Vec<Container>> {
    let file = File::new("compose.yaml", yaml::read(text)?, env);
    let around = Around {
        apps: &[],
        names: &mut Names::default(),
        taken: &mut Taken::default(),
        module: &mut |_, _, _, _| None,
    };
    Some(blocks(&file, around).containers)
}

fn blocks(file: &File<'_>, mut around: Around<'_>) -> Read {
    let mut read = Read::default();
    let mut links = Links::default();
    let mut planned = Vec::new();
    let mut own = Vec::new();
    for (name, node) in file.services() {
        if let Some(code) = own_code(name, node, around.apps) {
            links.without.insert(name.to_owned());
            own.push((name, node, code));
            continue;
        }
        match plan(
            file,
            name,
            node,
            &mut around,
            &mut links,
            &mut read.left_out,
        ) {
            Ok(Some(p)) => planned.push(p),
            Ok(None) => {}
            Err(why) => {
                links.without.insert(name.to_owned());
                read.left_out.push(why);
            }
        }
    }
    if file.root.get("include").is_some() {
        read.left_out.push(format!(
            "{} includes other files, which were not read",
            file.name
        ));
    }
    // What the file orders comes first, so that a value never turns it round.
    let after: Vec<service::After> = planned
        .iter()
        .map(|p| service::after(p, &mut links))
        .collect();
    let mut empty = BTreeSet::new();
    for (p, after) in planned.iter().zip(after) {
        read.containers
            .push(service::container(file, p, after, &mut links, &mut empty));
    }
    // After the blocks that run, which have the ports first.
    for service in own {
        draft(file, service, &mut around, &mut links, &mut read);
    }
    if !empty.is_empty() {
        let names: Vec<String> = empty.into_iter().collect();
        let said = format!(
            "the volumes of {} start empty here ({}): doze keeps volumes of its own, and Compose's are not touched or copied",
            file.name,
            names.join(", ")
        );
        read.left_out.insert(0, said);
    }
    let remarks = read.containers.iter_mut().flat_map(|c| &mut c.remarks);
    let remarks = remarks.chain(
        read.drafts
            .iter_mut()
            .flat_map(|d| [&mut d.why, &mut d.said]),
    );
    remarks.chain(&mut read.left_out).for_each(one_line);
    read
}

/// Whether the service runs this project's own code: the program found under its name, or one that the file builds.
fn own_code(name: &str, node: &Node, apps: &[String]) -> Option<Code> {
    if apps.contains(&slug(name)) {
        return Some(Code::Found);
    }
    node.get("build").map(|_| Code::Built)
}

/// The service as a draft in `read`, or a line where the file sets nothing for it.
fn draft(
    file: &File<'_>,
    (name, node, code): (&str, &Node, Code),
    around: &mut Around<'_>,
    links: &mut Links,
    read: &mut Read,
) {
    let port = match code {
        Code::Built => ports::of(node, None, &file.dotenv, around.taken),
        // The app has a port of its own.
        Code::Found => ports::of(node, None, &file.dotenv, &mut Taken::default()),
    };
    match draft::of(file, (name, node, code), port, links) {
        Some(d) => {
            if code == Code::Built {
                around.names.hold(&slug(name));
            }
            read.drafts.push(d);
        }
        None => read.left_out.push(format!(
            "{}'s {name} is the app {} below",
            file.name,
            slug(name)
        )),
    }
}

/// The image of a service that gets a block, as Compose would read it; `Err` says why it gets none.
fn image(file: &File<'_>, name: &str, node: &Node) -> Result<String, String> {
    let written = node.get("image").and_then(Node::text).unwrap_or_default();
    Value::read(written)
        .resolve(&file.dotenv)
        .filter(|i| !i.is_empty() && !i.contains(char::is_whitespace))
        .ok_or_else(|| match written {
            "" => format!("{}'s {name} has no image, so it has no block", file.name),
            _ => format!(
                "{}'s {name} has no block: nothing sets the variable in its image ({written})",
                file.name
            ),
        })
}

/// What a service is to become. `Err` says why it has no block; `None` is a module, which has one of its own.
fn plan<'n>(
    file: &File<'_>,
    name: &'n str,
    node: &'n Node,
    around: &mut Around<'_>,
    links: &mut Links,
    left_out: &mut Vec<String>,
) -> Result<Option<Planned<'n>>, String> {
    let image = image(file, name, node)?;
    let recipe = recipes::for_image(&image);
    let named = Image::read(&image);
    let base = named.name;
    if recipe.is_none()
        && let Some((module, port)) = (around.module)(
            named.repository(),
            format!("{} has a {base} service", file.name),
            around.names,
            around.taken,
        )
    {
        links.targets.insert(
            name.to_owned(),
            Target {
                reference: format!("module.{module}"),
                port,
                fronted: port,
                enabled: true,
            },
        );
        let set = |(k, _): &(&str, &Node)| !matches!(*k, "image" | "ports");
        if node.entries().iter().any(set) {
            left_out.push(format!(
                "{}'s {name} is the module {module}: what the file sets for it is not copied",
                file.name
            ));
        }
        return Ok(None);
    }
    let label = around.names.take(name);
    let port = ports::of(node, recipe.map(|(r, _)| r), &file.dotenv, around.taken);
    let pulls = recipe.is_none_or(|(r, whole)| !whole || r.pulls());
    let enabled = pulls && !service::of_a_profile(node);
    links.targets.insert(
        name.to_owned(),
        Target {
            reference: format!("container.{label}"),
            port: port.inside,
            fronted: port.fronted(),
            enabled,
        },
    );
    Ok(Some(Planned {
        name,
        node,
        label,
        recipe,
        image,
        port,
        enabled,
        code: None,
    }))
}
