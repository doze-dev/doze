//! A Compose service's volumes, folders, secrets and configs, as the `volume` and `mount` blocks of a container.

use super::File;
use super::interpolate::Value;
use crate::container::{Mount, NO_VERSION, Volume};
use crate::expr::Expr;
use crate::recipes::{Data, Kept, POSTGRES_17, Recipe};
use crate::yaml::Node;
use std::collections::BTreeSet;

/// What a service keeps and sees.
#[derive(Debug, Default)]
pub(super) struct Storage {
    pub(super) volumes: Vec<Volume>,
    pub(super) mounts: Vec<Mount>,
    pub(super) remarks: Vec<String>,
    /// The named volumes this service has used so far.
    sources: BTreeSet<String>,
    /// The volumes the file names, which Compose may have filled already.
    pub(super) named: BTreeSet<String>,
    /// The folders kept in memory.
    memory: Vec<String>,
}

/// One entry of `volumes`, however it is written.
struct Entry {
    kind: Kind,
    source: Value,
    path: String,
    read_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Named,
    Bind,
    Memory,
}

/// Whether a source is a path of this machine, and not a volume's name.
fn is_path(source: &str) -> bool {
    source.starts_with(['.', '/', '~', '$'])
}

fn entry(node: &Node, file: &File<'_>) -> Option<Entry> {
    let resolve = |t: &str| Value::read(t).resolve(&file.dotenv);
    if let Some(text) = node.text() {
        // Only a `:` outside `${…}` parts the fields.
        let (mut fields, mut braces) = (vec![String::new()], 0u32);
        for c in text.chars() {
            match c {
                '{' => braces += 1,
                '}' => braces = braces.saturating_sub(1),
                ':' if braces == 0 => {
                    fields.push(String::new());
                    continue;
                }
                _ => {}
            }
            fields.last_mut()?.push(c);
        }
        let (source, path, mode) = match fields.as_slice() {
            [path] => ("", path.as_str(), ""),
            [source, path] => (source.as_str(), path.as_str(), ""),
            [source, path, mode] => (source.as_str(), path.as_str(), mode.as_str()),
            _ => return None,
        };
        // A variable may hold either; one that nothing sets is said by `mount`.
        let bind = match resolve(source).filter(|s| !s.is_empty()) {
            Some(known) => is_path(&known),
            None => is_path(source),
        };
        return Some(Entry {
            kind: if bind { Kind::Bind } else { Kind::Named },
            source: Value::read(source),
            path: resolve(path)?,
            read_only: mode.split(',').any(|m| m == "ro"),
        });
    }
    let field = |k: &str| node.get(k).and_then(Node::text);
    Some(Entry {
        kind: match field("type") {
            Some("bind") => Kind::Bind,
            Some("tmpfs") => Kind::Memory,
            Some("volume") | None => Kind::Named,
            Some(_) => return None,
        },
        source: Value::read(field("source").or(field("src")).unwrap_or_default()),
        path: resolve(field("target").or(field("dst")).or(field("destination"))?)?,
        read_only: node.get("read_only").is_some_and(Node::is_true),
    })
}

/// A volume's name as the engine takes it; one with no name is called after its path.
fn volume_name(source: &str, path: &str) -> String {
    let from = if source.is_empty() { path } else { source };
    let name: String = from
        .trim_matches('/')
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_start_matches(['-', '_', '.']);
    if name.is_empty() {
        "data".into()
    } else {
        name.to_owned()
    }
}

impl Storage {
    /// Whether something is at `path` already: a container has one thing at a path.
    fn holds(&self, path: &str) -> bool {
        self.volumes.iter().any(|v| same(&v.path, path))
            || self.mounts.iter().any(|m| same(&m.path, path))
    }

    fn volume(&mut self, name: &str, path: String, read_only: bool) {
        let name = crate::free::free_name(name, |n| self.volumes.iter().any(|v| v.name == n));
        self.volumes.push(Volume {
            name,
            path,
            read_only,
        });
    }

    /// A folder or a file of this machine. One that a variable names stays a mount whatever the variable is: an empty
    /// volume in its place would hide what is in the folder.
    fn mount(&mut self, source: &Value, path: String, read_only: bool, file: &File<'_>) {
        let (source, unset) = source.defaulted(&file.dotenv).as_source(&file.dotenv);
        let mut source = source.expr(&mut |t, _| Expr::from(t), &mut |_, _| {});
        if source.is_empty() {
            self.remarks
                .push(format!("nothing is mounted at {path}: its source is empty"));
            return;
        }
        if source.mentions("docker.sock") {
            self.remarks.push(
                "the Docker socket is not mounted: doze gives no container its engine".into(),
            );
            return;
        }
        if !unset.is_empty() {
            self.remarks.push(format!(
                "what is mounted at {path} is named by {}, which nothing in the project sets: set it where doze runs, or write the folder here",
                unset.join(" and ")
            ));
        }
        if let Some(rest) = source.literal().and_then(|s| s.strip_prefix('~')) {
            let rest = Expr::from(rest);
            source = Expr::code("env(\"HOME\")".into());
            source.push(rest);
        }
        self.mounts.push(Mount {
            source,
            path,
            read_only,
        });
    }

    fn add(&mut self, node: &Node, file: &File<'_>) {
        let Some(e) = entry(node, file).filter(|e| e.path.starts_with('/')) else {
            let said = node.text().unwrap_or("one written as a map");
            self.remarks.push(format!(
                "a volume is not carried over ({said}): doze cannot read it"
            ));
            return;
        };
        if e.kind == Kind::Memory {
            return self.in_memory(e.path);
        }
        if self.holds(&e.path) {
            self.remarks
                .push(format!("{} is mounted twice: the first is kept", e.path));
            return;
        }
        if e.kind == Kind::Bind {
            return self.mount(&e.source, e.path, e.read_only, file);
        }
        let source = e.source.resolve(&file.dotenv).unwrap_or_default();
        let top = file.top("volumes", &source);
        if let Some((folder, read_only)) = top.and_then(folder) {
            let folder = Value::read(folder);
            return self.mount(&folder, e.path, e.read_only || read_only, file);
        }
        self.not_carried(top, &source, node, file);
        if top.is_some_and(external) {
            self.remarks.push(format!(
                "the volume {source} was made outside {}: here it is a new, empty one",
                file.name
            ));
        } else if file.uses_of_volume(&source) > 1 {
            self.remarks.push(format!(
                "the volume {source} is shared with another service in {}: here each block has its own",
                file.name
            ));
        }
        if !source.is_empty() && !self.sources.insert(source.clone()) {
            self.remarks.push(format!(
                "the volume {source} is mounted at two paths in {}: here each path has a volume of its own",
                file.name
            ));
        }
        if !source.is_empty() && !top.is_some_and(external) {
            self.named.insert(source.clone());
        }
        self.volume(&volume_name(&source, &e.path), e.path, e.read_only);
    }

    /// Says what the file sets for the volume `source`, and for this use of it, that a `volume` block has no word for.
    fn not_carried(&mut self, top: Option<&Node>, source: &str, node: &Node, file: &File<'_>) {
        let plain = |(k, v): &(&str, &Node)| match *k {
            "driver" => v.text() == Some("local"),
            "external" | "labels" => true,
            k => k.starts_with("x-"),
        };
        let set = top.map(Node::entries).unwrap_or_default();
        let mut words: Vec<&str> = set
            .into_iter()
            .filter(|e| !plain(e))
            .map(|(k, _)| k)
            .collect();
        let here = node.get("volume").map(Node::entries).unwrap_or_default();
        words.extend(here.iter().map(|(k, _)| *k));
        if !words.is_empty() {
            self.remarks.push(format!(
                "of the volume {source}, not carried over from {}: {}",
                file.name,
                words.join(", ")
            ));
        }
    }

    fn in_memory(&mut self, path: String) {
        self.remarks.push(format!(
            "{path} is not kept in memory: doze has no tmpfs, so it lasts as long as the container"
        ));
        self.memory.push(path);
    }

    /// A secret or a config: a file of the project is mounted where Compose puts it.
    fn handed(&mut self, node: &Node, kind: &str, file: &File<'_>) {
        let field = |k: &str| node.get(k).and_then(Node::text);
        let name = node.text().or(field("source")).unwrap_or_default();
        let target = field("target").unwrap_or(name);
        let folder = if kind == "secrets" {
            "/run/secrets/"
        } else {
            "/"
        };
        let path = if target.starts_with('/') {
            target.to_owned()
        } else {
            format!("{folder}{target}")
        };
        let from = file.top(kind, name).and_then(|n| n.get("file"));
        match from.and_then(Node::text) {
            Some(source) if !self.holds(&path) => {
                self.mount(&Value::read(source), path, true, file);
            }
            _ => self.remarks.push(format!(
                "{path} is not there: {name} of {kind} is not a file of the project"
            )),
        }
    }

    /// The paths of all that is kept.
    fn paths(&self) -> impl Iterator<Item = &str> {
        let volumes = self.volumes.iter().map(|v| v.path.as_str());
        volumes
            .chain(self.mounts.iter().map(|m| m.path.as_str()))
            .chain(self.memory.iter().map(String::as_str))
    }

    /// The recipe's own data folder: kept when the file says nothing of it, and at its new place for a Postgres whose
    /// volume or folder is still where the versions before 18 kept their data. `moved` is the folder the service's
    /// variables put the data in.
    fn data(&mut self, recipe: &Recipe, image: &str, moved: Option<&str>) {
        let (usual, own) = match (recipe.kept(image, false), moved) {
            (Kept::At { path, own }, _) => (path, own),
            (Kept::Unknown, Some(moved)) => (moved, false),
            (Kept::Unknown, None) => {
                // Either place may be the right one: what the file gives stays where it is.
                let either = |p: &str| within(p, POSTGRES_17) || within("/var/lib/postgresql", p);
                if !self.paths().any(either) {
                    self.remarks.push(NO_VERSION.into());
                }
                return;
            }
            (Kept::Nowhere, _) => return,
        };
        let path = moved.unwrap_or(usual);
        let old = POSTGRES_17;
        if recipe.data == Data::Postgres && moved.is_none() && usual != old && !self.holds(usual) {
            let volumes = self.volumes.iter_mut().map(|v| &mut v.path);
            let mounts = self.mounts.iter_mut().map(|m| &mut m.path);
            for path in volumes
                .chain(mounts)
                .filter(|p| p.trim_end_matches('/') == old)
            {
                usual.clone_into(path);
                self.remarks.push(format!(
                    "its data is in {usual} since Postgres 18, not in {old} as the file says"
                ));
            }
        }
        // An image's own volume hides what is mounted above it.
        let hidden = |p: &str| own && !same(p, usual) && within(p, usual) && within(usual, path);
        if self.paths().any(|p| within(p, path) && !hidden(p)) {
            return;
        }
        let above = self.paths().find(|p| hidden(p)).map(str::to_owned);
        if let Some(above) = above {
            self.remarks.push(format!(
                "what is at {above} does not hold its data: the image has a volume of its own at {usual}, so a new one is added there"
            ));
        }
        self.volume("data", path.to_owned(), false);
    }
}

/// Whether two paths are one.
fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Whether `path` is `folder` or in it.
fn within(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// The folder of this machine a top-level volume stands for (`driver_opts` that bind one), and whether it is only read.
fn folder(volume: &Node) -> Option<(&str, bool)> {
    let options = volume.get("driver_opts")?;
    let text = |k: &str| options.get(k).and_then(Node::text);
    let mut how = text("o").unwrap_or_default().split(',').map(str::trim);
    let binds = how.clone().any(|o| matches!(o, "bind" | "rbind"));
    let local = volume.get("driver").and_then(Node::text);
    let here = matches!(local, None | Some("local"))
        && matches!(text("type"), None | Some("none" | "bind"));
    let device = text("device").filter(|d| !d.is_empty() && binds && here)?;
    Some((device, how.any(|o| o == "ro")))
}

/// Whether a volume of the file is made elsewhere.
fn external(volume: &Node) -> bool {
    volume
        .get("external")
        .is_some_and(|e| e.is_true() || matches!(e, Node::Map(_)))
}

/// What `service` keeps and sees. `image` is its image as Compose would read it, `data` the folder its variables put
/// the data in.
pub(super) fn of(
    service: &Node,
    recipe: Option<&Recipe>,
    image: &str,
    data: Option<&str>,
    file: &File<'_>,
) -> Storage {
    let mut s = Storage::default();
    let list = |key: &str| service.get(key).map(Node::items).unwrap_or_default();
    for node in list("volumes") {
        s.add(node, file);
    }
    for path in list("tmpfs").into_iter().filter_map(Node::text) {
        let path = path.split(':').next().unwrap_or(path);
        s.in_memory(path.to_owned());
    }
    for kind in ["secrets", "configs"] {
        for node in list(kind) {
            s.handed(node, kind, file);
        }
    }
    if let Some(r) = recipe {
        s.data(r, image, data);
    }
    s
}
