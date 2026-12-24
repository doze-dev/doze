//! One Compose service as a `container` block: its image, variables, command and the rest, each kept as the file has
//! it, with a remark for whatever the block cannot say.

use super::interpolate::Value;
use super::links::{Links, Writer};
use super::{File, Planned, ready, volumes};
use crate::container::Container;
use crate::expr::Expr;
use crate::recipes::Recipe;
use crate::yaml::Node;
use std::collections::BTreeSet;

/// The words of a service that are read here, and those that change nothing on this machine.
const READ: [&str; 25] = [
    "image",
    "ports",
    "expose",
    "environment",
    "env_file",
    "command",
    "entrypoint",
    "volumes",
    "tmpfs",
    "healthcheck",
    "depends_on",
    "profiles",
    "secrets",
    "configs",
    "user",
    "working_dir",
    "platform",
    "init",
    "extends",
    "pull_policy",
    "stdin_open",
    "tty",
    "attach",
    "annotations",
    "develop",
];

/// What a block waits for.
#[derive(Debug, Default)]
pub(super) struct After {
    references: Vec<String>,
    remarks: Vec<String>,
}

/// `depends_on` as `after`: Compose's plain form waits for a start, and here for readiness, which is what it is
/// written for.
pub(super) fn after(p: &Planned<'_>, links: &mut Links) -> After {
    let mut out = After::default();
    let Some(node) = p.node.get("depends_on") else {
        return out;
    };
    let wanted: Vec<(&str, Option<&str>)> = match node {
        Node::Map(_) => node
            .entries()
            .into_iter()
            .map(|(name, n)| (name, n.get("condition").and_then(Node::text)))
            .collect(),
        list => list
            .items()
            .into_iter()
            .filter_map(|n| Some((n.text()?, None)))
            .collect(),
    };
    let mut refer = |r: String| {
        if !out.references.contains(&r) {
            out.references.push(r);
        }
    };
    for (name, condition) in wanted {
        if condition == Some("service_completed_successfully") {
            out.remarks.push(format!(
                "it waited for {name} to end: a block waits for a task to end, not for a container"
            ));
            continue;
        }
        match links.join(p.name, name) {
            Ok(t) if condition == Some("service_started") => {
                refer(format!("started({})", t.reference));
            }
            Ok(t) => refer(t.reference),
            Err(why) => out
                .remarks
                .push(format!("it does not wait for {name}, {why}")),
        }
    }
    out
}

/// What is gathered while a service's values are read.
struct Reader<'f, 'l> {
    file: &'f File<'f>,
    writer: Writer<'l>,
    /// The variables that must be set where doze runs.
    unset: BTreeSet<String>,
}

impl Reader<'_, '_> {
    fn expr(&mut self, key: &str, text: &str) -> Expr {
        let Reader {
            file,
            writer,
            unset,
        } = self;
        Value::read(text).expr(
            &mut |t, place| writer.write(key, t, place),
            &mut |name, has_default| {
                if !has_default || file.dotenv.contains_key(name) {
                    unset.insert(name.to_owned());
                }
            },
        )
    }

    /// `command` or `entrypoint`: a list as it is, a line split as a shell splits it.
    fn argv(&mut self, node: &Node, key: &str) -> Vec<Expr> {
        let Some(found) = node.get(key) else {
            return Vec::new();
        };
        if let Some(line) = found.text() {
            let line = self.expr(key, line);
            return line.words().unwrap_or_else(|| {
                let shell = ["/bin/sh", "-c"].map(Expr::from);
                shell.into_iter().chain([line]).collect()
            });
        }
        let words = found.items().into_iter().filter_map(Node::text);
        words.map(|w| self.expr(key, w)).collect()
    }

    fn environment(&mut self, node: &Node) -> Vec<(String, Expr)> {
        let Some(found) = node.get("environment") else {
            return Vec::new();
        };
        let mut out: Vec<(String, Expr)> = Vec::new();
        let list = matches!(found, Node::List(_));
        let entries: Vec<(&str, Option<&str>)> = if list {
            let split = |t| match str::split_once(t, '=') {
                Some((k, v)) => (k, Some(v)),
                None => (t, None),
            };
            let texts = found.items().into_iter().filter_map(Node::text);
            texts.map(split).collect()
        } else {
            let entries = found.entries().into_iter();
            entries.map(|(k, v)| (k, v.text())).collect()
        };
        for (key, value) in entries {
            // A name with no value is the machine's own.
            let value = match value {
                Some(v) => self.expr(key, v),
                None => self.expr(key, &format!("${{{key}}}")),
            };
            out.retain(|(k, _)| k != key);
            if !key.is_empty() {
                out.push((key.to_owned(), value));
            }
        }
        self.writer.ports(&mut out);
        out
    }
}

/// The password a server is given in its command (`--requirepass`).
fn command_password(command: &[Expr]) -> Option<&Expr> {
    let at = command
        .iter()
        .position(|w| w.literal() == Some("--requirepass"))?;
    command.get(at + 1).filter(|p| !p.is_empty())
}

/// The block's `url`, or why it has none.
fn url(recipe: &Recipe, whole: bool, c: &Container) -> (Option<Expr>, Option<String>) {
    let password = command_password(&c.command);
    let Some(login) = recipe.login else {
        // A shell line, which is not taken apart here.
        let asks = |w: &Expr| w.mentions("--requirepass");
        if password.is_none() && c.command.iter().chain(&c.entrypoint).any(asks) {
            let why = format!(
                "it has no url, as its password is set in a shell line; write it: url = \"{}://:PASSWORD@$HOST:$PORT\"",
                recipe.scheme
            );
            return (None, Some(why));
        }
        return (recipe.url(&c.env, password), None);
    };
    let write = format!(
        "write it: url = \"{}://USER:PASSWORD@$HOST:$PORT/NAME\"",
        recipe.scheme
    );
    if !whole {
        return (
            None,
            Some(format!(
                "it has no url, as doze does not know how this image signs a client in; {write}"
            )),
        );
    }
    let has = |names: &[&str]| c.env.iter().any(|(k, _)| names.contains(&k.as_str()));
    let elsewhere = c.env.iter().any(|(k, _)| {
        let k = k.strip_suffix("_FILE").unwrap_or_default();
        [
            login.user,
            login.password,
            login.database,
            login.admin_password,
        ]
        .iter()
        .any(|names| names.contains(&k))
    });
    let known = has(login.password) || has(login.admin_password);
    if elsewhere || c.env_file.is_some() && !known {
        return (
            None,
            Some(format!(
                "it has no url, as its login is in a file, which doze does not copy here; {write}"
            )),
        );
    }
    (recipe.url(&c.env, password), None)
}

/// The words of the service nothing here reads.
fn not_carried(p: &Planned<'_>, file: &File<'_>) -> Option<String> {
    let words: Vec<&str> = p
        .node
        .entries()
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| !READ.contains(k) && !k.starts_with("x-"))
        .collect();
    (!words.is_empty())
        .then(|| format!("not carried over from {}: {}", file.name, words.join(", ")))
}

/// The arguments that are one word each.
fn simple(c: &mut Container, node: &Node, r: &mut Reader<'_, '_>) {
    let text = |key: &str| node.get(key).and_then(Node::text);
    if let Some(user) = text("user").filter(|u| !u.is_empty()) {
        c.user = Some(r.expr("user", user));
    }
    if let Some(dir) = text("working_dir").and_then(|d| Value::read(d).resolve(&r.file.dotenv)) {
        if dir.starts_with('/') {
            c.workdir = dir;
        } else {
            c.remarks.push(format!(
                "its working_dir ({dir}) is not a full path, so the image's is used"
            ));
        }
    }
    match text("platform") {
        None => {}
        Some("linux/arm64/v8" | "linux/arm64") => c.platform = "linux/arm64".into(),
        Some("linux/amd64") => c.platform = "linux/amd64".into(),
        Some(other) => c.remarks.push(format!(
            "the platform {other} is not one doze runs: linux/amd64 and linux/arm64 are"
        )),
    }
    if text("init") == Some("false") {
        c.init = Some(false);
    }
    if !c.enabled {
        c.remarks.push(format!(
            "off, as {} runs it only with a profile: take out `enabled = false` to run it",
            r.file.name
        ));
    }
    if node.get("extends").is_some() {
        c.remarks.push(
            "it extends another service, which was not read: what that sets is missing here".into(),
        );
    }
}

fn env_file(c: &mut Container, node: &Node, r: &mut Reader<'_, '_>) {
    let files = node.get("env_file").map(Node::items).unwrap_or_default();
    let paths: Vec<&str> = files
        .into_iter()
        .filter_map(|n| n.text().or_else(|| n.get("path").and_then(Node::text)))
        .filter(|p| !p.is_empty())
        .collect();
    if let [first, rest @ ..] = paths.as_slice() {
        let value = Value::read(first).defaulted(&r.file.dotenv);
        c.env_file = Some(value.expr(&mut |t, _| Expr::from(t), &mut |_, _| {}));
        if !rest.is_empty() {
            c.remarks.push(format!(
                "a container has one env_file: put {} into {first}",
                rest.join(" and ")
            ));
        }
    }
}

/// The folder its variables put the data in (`PGDATA`).
fn data_folder(env: &[(String, Expr)]) -> Option<String> {
    let set = env.iter().find(|(k, _)| k == "PGDATA")?;
    let path = set.1.literal()?;
    path.starts_with('/').then(|| path.to_owned())
}

/// The block's start: why it is here, its image and port, and what is known of the image.
fn head(file: &File<'_>, p: &Planned<'_>) -> Container {
    let known = p.recipe.map(|(r, _)| r);
    let mut c = Container::bare(&p.label, "");
    let base = crate::files::image_base(&p.image);
    c.why = match known {
        Some(_) => format!("{} has a {base} service", file.name),
        None => format!("{} has a {} service ({})", file.name, p.name, p.image),
    }
    .replace(char::is_control, " ");
    let image = p.node.get("image").and_then(Node::text).unwrap_or_default();
    c.image = Value::read(image)
        .defaulted(&file.dotenv)
        .expr(&mut |t, _| Expr::from(t), &mut |_, _| {});
    (c.port, c.host_port, c.udp) = (p.port.inside, p.port.host, p.port.udp);
    c.enabled = p.enabled;
    if let Some(r) = known {
        (c.speaks, c.database) = (r.speaks, r.database);
        // What a recipe says of its port is said by the file's own ports, when it has them.
        if !r.note.is_empty() && (r.image.is_empty() || p.node.get("ports").is_none()) {
            c.remarks.push(r.note.into());
        }
    }
    if file.ends(p.name) {
        c.remarks.push("another service waits for it to end, and a container is kept running here: if it only prepares something, write it as a task".into());
    }
    c
}

/// The block for the service `p`.
pub(super) fn container(
    file: &File<'_>,
    p: &Planned<'_>,
    after: After,
    links: &mut Links,
) -> Container {
    let known = p.recipe.map(|(r, _)| r);
    let whole = p.recipe.filter(|(_, whole)| *whole).map(|(r, _)| r);
    let mut c = head(file, p);
    let mut r = Reader {
        file,
        writer: Writer::new(links, p.name),
        unset: BTreeSet::new(),
    };
    c.env = r.environment(p.node);
    env_file(&mut c, p.node, &mut r);
    c.entrypoint = r.argv(p.node, "entrypoint");
    c.command = r.argv(p.node, "command");
    simple(&mut c, p.node, &mut r);
    let usual = whole
        .filter(|r| r.port == c.port)
        .map(|r| (r, r.ready_for(&c.env)));
    let unset = &mut r.unset;
    let ready = ready::of(p.node, usual, c.port > 0, &mut |name, has_default| {
        if !has_default || file.dotenv.contains_key(name) {
            unset.insert(name.to_owned());
        }
    });
    (c.ready, c.ready_timeout) = (ready.probe, ready.timeout);
    let storage = volumes::of(
        p.node,
        whole,
        &p.image,
        data_folder(&c.env).as_deref(),
        file,
    );
    (c.volumes, c.mounts) = (storage.volumes, storage.mounts);
    c.after = after.references;
    c.remarks.extend(p.port.remarks.iter().cloned());
    c.remarks.extend(ready.remarks);
    c.remarks.extend(storage.remarks);
    c.remarks.extend(after.remarks);
    if let Some(recipe) = known.filter(|_| c.port > 0 && !c.udp) {
        let (url, why) = url(recipe, whole.is_some(), &c);
        c.url = url;
        c.remarks.extend(why.filter(|_| c.url.is_none()));
    }
    c.remarks.append(&mut r.writer.remarks);
    if !r.unset.is_empty() {
        let names: Vec<String> = r.unset.into_iter().collect();
        c.remarks.push(format!(
            "set where doze runs, as doze.hcl does not read .env: {}",
            names.join(", ")
        ));
    }
    c.remarks.extend(not_carried(p, file));
    for remark in &mut c.remarks {
        // One line each: a comment ends with its line.
        *remark = remark.replace(char::is_control, " ");
    }
    c
}
