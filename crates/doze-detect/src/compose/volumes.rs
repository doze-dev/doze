//! A Compose service's volumes, folders, secrets and configs, as the `volume` and `mount` blocks of a container.

use super::File;
use super::interpolate::Value;
use crate::container::{Mount, Volume};
use crate::expr::Expr;
use crate::recipes::{Data, Recipe};
use crate::yaml::Node;

/// What a service keeps and sees.
#[derive(Debug, Default)]
pub(super) struct Storage {
    pub(super) volumes: Vec<Volume>,
    pub(super) mounts: Vec<Mount>,
    pub(super) remarks: Vec<String>,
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
        let same = |p: &str| p.trim_end_matches('/') == path.trim_end_matches('/');
        self.volumes.iter().any(|v| same(&v.path)) || self.mounts.iter().any(|m| same(&m.path))
    }

    fn volume(&mut self, name: &str, path: String, read_only: bool) {
        let taken = |n: &str| self.volumes.iter().any(|v| v.name == n);
        let free = (2u32..)
            .map(|i| format!("{name}{i}"))
            .find(|n| !taken(n))
            .filter(|_| taken(name));
        self.volumes.push(Volume {
            name: free.unwrap_or_else(|| name.to_owned()),
            path,
            read_only,
        });
    }

    /// A folder or a file of this machine; a source with nothing to say what it is, is said.
    fn mount(&mut self, source: &Value, path: String, read_only: bool, file: &File<'_>) {
        let known = source.resolve(&file.dotenv).filter(|s| !s.is_empty());
        let Some(known) = known else {
            self.remarks.push(format!(
                "nothing is mounted at {path}: nothing sets the variable that names the folder"
            ));
            return;
        };
        if known.ends_with("docker.sock") {
            self.remarks.push(
                "the Docker socket is not mounted: doze gives no container its engine".into(),
            );
            return;
        }
        let mut source = source
            .defaulted(&file.dotenv)
            .expr(&mut |t, _| Expr::from(t), &mut |_, _| {});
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
        if file.top("volumes", &source).is_some_and(external) {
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
        self.volume(&volume_name(&source, &e.path), e.path, e.read_only);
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

    /// The recipe's own data folder: kept when the file says nothing of it, and at its new place for a Postgres whose
    /// volume or folder is still where the versions before 18 kept their data.
    fn data(&mut self, recipe: &Recipe, image: &str, moved: Option<&str>) {
        let Some(usual) = recipe.data_path(image, false) else {
            return;
        };
        let path = moved.unwrap_or(usual);
        let within = |p: &str| {
            let p = p.trim_end_matches('/');
            path == p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/'))
        };
        let old = "/var/lib/postgresql/data";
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
        // Up to 17 the image has a volume of its own at the data folder, which hides one mounted above it.
        let covers = |p: &str| {
            if recipe.data == Data::Postgres && moved.is_none() {
                p.trim_end_matches('/') == path
            } else {
                within(p)
            }
        };
        let kept = self.volumes.iter().map(|v| &v.path);
        let mut all = kept
            .chain(self.mounts.iter().map(|m| &m.path))
            .chain(&self.memory);
        if !all.any(|p| covers(p)) {
            self.volume("data", path.to_owned(), false);
        }
    }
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
