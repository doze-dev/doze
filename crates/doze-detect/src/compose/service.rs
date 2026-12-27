//! One Compose service as a `container` block: its image, variables, command and the rest, each kept as the file has
//! it, with a remark for whatever the block cannot say.

use super::interpolate::Value;
use super::links::{Links, Writer};
use super::{File, Planned, ready, volumes};
use crate::container::Container;
use crate::expr::Expr;
use crate::image::Image;
use crate::recipes::Recipe;
use crate::render::quote;
use crate::yaml::Node;
use doze_order::Keyed;
use std::collections::{BTreeMap, BTreeSet};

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

/// The words of a service that becomes an app which are read, and those that mean nothing for one.
const READ_FOR_AN_APP: [&str; 14] = [
    "build",
    "image",
    "ports",
    "expose",
    "environment",
    "env_file",
    "command",
    "healthcheck",
    "depends_on",
    "profiles",
    "extends",
    "pull_policy",
    "platform",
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

/// The variables of `environment` with their values as they are written, the last of one name. A name with no value is
/// the machine's own.
pub(super) fn variables(service: &Node) -> Vec<(&str, String)> {
    let Some(found) = service.get("environment") else {
        return Vec::new();
    };
    let entries: Vec<(&str, Option<&str>)> = if matches!(found, Node::List(_)) {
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
    let mut out: Vec<(&str, String)> = Vec::new();
    for (key, value) in entries.into_iter().filter(|(k, _)| !k.is_empty()) {
        out.retain(|(k, _)| *k != key);
        let own = || format!("${{{key}}}");
        out.push((key, value.map_or_else(own, str::to_owned)));
    }
    out
}

/// What is gathered while a service's values are read.
struct Reader<'f, 'l> {
    file: &'f File<'f>,
    writer: Writer<'l>,
    /// The variables `env()` does not find ([`File::to_be_told`]).
    unset: BTreeSet<String>,
}

impl Reader<'_, '_> {
    fn expr(&mut self, key: &str, text: &str) -> Expr {
        self.value(key, &Value::read(text))
    }

    fn value(&mut self, key: &str, value: &Value) -> Expr {
        let Reader {
            file,
            writer,
            unset,
        } = self;
        value.expr(
            &mut |t, place| writer.write(key, t, place),
            &mut |name, has_default| {
                if file.to_be_told(name, has_default) {
                    unset.insert(name.to_owned());
                }
            },
        )
    }

    /// A line of arguments, in words.
    fn line(&mut self, line: &str, key: &str) -> Vec<Expr> {
        let line = Value::read(line).spelled_out(&self.file.dotenv);
        let read = self.value(key, &line.value);
        let Some(words) = read.words() else {
            let shell = ["/bin/sh", "-c"].map(Expr::from);
            return shell.into_iter().chain([read]).collect();
        };
        for name in line.written {
            self.writer.remarks.push(format!(
                "{key}: {name} is several arguments, which one variable cannot be here: its default is written out"
            ));
        }
        // What a flag is given (`--requirepass $PASSWORD`) is one argument.
        let mut flag = false;
        for (word, alone) in &words {
            let text = word.hcl();
            let is = |n: &&String| text.starts_with(&format!("env({}", quote(n)));
            if let Some(name) = line.unsure.iter().find(is).filter(|_| *alone && !flag) {
                self.writer.remarks.push(format!(
                    "{key}: {name} is one argument here: if it holds several, write them out"
                ));
            }
            flag = word
                .literal()
                .is_some_and(|w| w.starts_with('-') && !w.contains('='));
        }
        words.into_iter().map(|(w, _)| w).collect()
    }

    /// `command` or `entrypoint`: a list as it is, a line split as a shell splits it.
    fn argv(&mut self, node: &Node, key: &str) -> Vec<Expr> {
        let Some(found) = node.get(key) else {
            return Vec::new();
        };
        if let Some(line) = found.text() {
            return self.line(line, key);
        }
        let words = found.items().into_iter().filter_map(Node::text);
        words.map(|w| self.expr(key, w)).collect()
    }

    fn environment(&mut self, node: &Node) -> Vec<(String, Expr)> {
        let found = variables(node);
        let mut out: Vec<(String, Expr)> = Vec::new();
        for (key, value) in &found {
            out.push(((*key).to_owned(), self.expr(key, value)));
        }
        let read = |v: &str| Value::read(v).resolve(&self.file.dotenv);
        let values: BTreeMap<&str, Option<String>> =
            found.iter().map(|(k, v)| (*k, read(v))).keyed();
        self.writer.ports(&mut out, &values);
        out
    }
}

/// What a person has to do about the variables `env()` does not find ([`File::to_be_told`]).
fn to_be_set(names: BTreeSet<String>, file: &File<'_>) -> Vec<String> {
    let (made, unset): (Vec<String>, Vec<String>) = names
        .into_iter()
        .partition(|name| file.written.contains_key(name));
    let say = |what: &str, names: &[String]| {
        (!names.is_empty()).then(|| format!("{what}: {}", names.join(", ")))
    };
    let unset = say("set in .env, or where doze runs", &unset);
    let made = say(
        "write the whole value in .env, as doze does not fill in a variable there",
        &made,
    );
    unset.into_iter().chain(made).collect()
}

/// The password a server is given in its command (`--requirepass`).
fn command_password(command: &[Expr]) -> Option<&Expr> {
    let at = command
        .iter()
        .position(|w| w.literal() == Some("--requirepass"))?;
    command.get(at + 1).filter(|p| !p.is_empty())
}

/// Why a block has no url, as its login is not known here; `None` when it is.
fn login_unknown(recipe: &Recipe, whole: bool, c: &Container) -> Option<&'static str> {
    let Some(login) = recipe.login else {
        // A shell line, which is not taken apart here.
        let asks = |w: &Expr| w.mentions("--requirepass");
        let hidden = command_password(&c.command).is_none()
            && c.command.iter().chain(&c.entrypoint).any(asks);
        return hidden.then_some("its password is set in a shell line");
    };
    if !whole {
        return Some("doze does not know how this image signs a client in");
    }
    let has = |names: &[&str]| c.env.iter().any(|(k, _)| names.contains(&k.as_str()));
    let all = [
        login.user,
        login.password,
        login.database,
        login.admin_password,
    ];
    let elsewhere = c.env.iter().any(|(k, _)| {
        let k = k.strip_suffix("_FILE").unwrap_or_default();
        all.iter().any(|names| names.contains(&k))
    });
    // What is not in `environment` may be in the file.
    let named = [login.user, login.password, login.database];
    let partly = named.iter().any(|names| !names.is_empty() && !has(names));
    if elsewhere || c.env_file.is_some() && partly {
        return Some("its login, or a part of it, is in a file, which doze does not copy here");
    }
    if has(login.made_up) && !has(login.user) {
        return Some("the image makes its administrator's password up when it first starts");
    }
    None
}

/// The block's `url`, or why it has none.
fn url(recipe: &Recipe, whole: bool, c: &Container) -> (Option<Expr>, Option<String>) {
    let found = recipe.url(&c.env, command_password(&c.command));
    let why = login_unknown(recipe, whole, c).or_else(|| {
        let refers = found.as_ref().is_some_and(Expr::refers);
        refers.then_some("its login reads another block, which a url cannot")
    });
    let Some(why) = why else {
        return (found, None);
    };
    let form = if recipe.login.is_some() {
        "USER:PASSWORD@$HOST:$PORT/NAME"
    } else {
        ":PASSWORD@$HOST:$PORT"
    };
    let why = format!(
        "it has no url, as {why}; write it: url = \"{}://{form}\"",
        recipe.scheme
    );
    (None, Some(why))
}

/// The words of the service nothing here reads.
fn not_carried(p: &Planned<'_>, file: &File<'_>) -> Option<String> {
    let read: &[&str] = match p.code {
        Some(_) => &READ_FOR_AN_APP,
        None => &READ,
    };
    let words: Vec<&str> = p
        .node
        .entries()
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| !read.contains(k) && !k.starts_with("x-"))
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
    if let Some(written) = text("working_dir") {
        let dir = Value::read(written).resolve(&r.file.dotenv);
        match dir.filter(|d| d.starts_with('/')) {
            Some(dir) => c.workdir = dir,
            None => c.remarks.push(format!(
                "its working_dir ({written}) is not a full path that is known here, so the image's is used"
            )),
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
    if of_a_profile(node) {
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

/// Whether Compose runs the service only when a profile of its is asked for.
pub(super) fn of_a_profile(node: &Node) -> bool {
    node.get("profiles").is_some_and(|p| !p.items().is_empty())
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
    let base = Image::read(&p.image).name;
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
    c.beside.clone_from(&p.port.beside);
    c.enabled = p.enabled;
    if let Some(r) = known {
        (c.speaks, c.database, c.sleep) = (r.speaks, r.database, r.sleep);
        if !r.note.is_empty() {
            c.remarks.push(r.note.to_owned());
        }
    }
    if file.ends(p.name) {
        c.remarks.push("another service waits for it to end, and a container is kept running here: if it only prepares something, write it as a task".into());
    }
    c
}

/// The variables of `recipe` its data is found by, where the file does not set them.
fn keep(c: &mut Container, recipe: &Recipe) {
    for (name, value) in recipe.keeps {
        if c.env.iter().any(|(k, _)| k == name) {
            continue;
        }
        c.env.push(((*name).to_owned(), Expr::from(*value)));
        c.remarks.push(format!(
            "{name} is added: the image keeps its data under that name, which is otherwise a new one each time the container is made"
        ));
    }
}

/// The block for the service `p`. `empty` gathers the volumes the file names that start empty here.
pub(super) fn container(
    file: &File<'_>,
    p: &Planned<'_>,
    after: After,
    links: &mut Links,
    empty: &mut BTreeSet<String>,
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
    if let Some(recipe) = whole {
        keep(&mut c, recipe);
    }
    let usual = whole.map(|r| {
        // A command that asks at the usual port finds nothing at another.
        let probe = if p.port.moved && r.ready.starts_with("exec(") {
            "tcp()".into()
        } else {
            r.ready_for(&c.env)
        };
        (r, probe)
    });
    let written = variables(p.node);
    let env: Vec<(&str, Value)> = written.iter().map(|(k, v)| (*k, Value::read(v))).collect();
    let unset = &mut r.unset;
    let ready = ready::of(p.node, usual, c.port > 0, &env, &mut |name, has_default| {
        if file.to_be_told(name, has_default) {
            unset.insert(name.to_owned());
        }
    });
    if let Some(r) = whole.filter(|r| !r.ready_note.is_empty())
        && ready.probe == r.ready_for(&c.env)
    {
        c.remarks.push(r.ready_note.into());
    }
    (c.ready, c.ready_timeout) = (ready.probe, ready.timeout);
    let mut storage = volumes::of(
        p.node,
        whole,
        &p.image,
        data_folder(&c.env).as_deref(),
        file,
    );
    empty.append(&mut storage.named);
    (c.volumes, c.mounts) = (storage.volumes, storage.mounts);
    c.after = after.references;
    c.remarks.extend(p.port.remarks.iter().cloned());
    c.remarks.extend(ready.remarks);
    c.remarks.extend(storage.remarks);
    c.remarks.extend(after.remarks);
    if let Some(recipe) = known.filter(|_| c.port > 0 && !c.udp) {
        let (url, why) = url(recipe, whole.is_some(), &c);
        c.url = url;
        c.remarks.extend(why);
    }
    c.remarks.append(&mut r.writer.remarks);
    c.remarks.extend(to_be_set(r.unset, file));
    c.remarks.extend(not_carried(p, file));
    c
}
