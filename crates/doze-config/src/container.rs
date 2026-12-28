//! `container` blocks: an image the containers engine runs, declared beside modules and apps (docs/port/containers/
//! stack-block.md). Go had no such block. A container is declared by name first, like a service (its port is in its
//! references before any block is decoded), then decoded here.
//!
//! Every word of the block is in [`words`], once, so renaming one is a change of one line.

use crate::attrs::join_host_port;
use crate::body::{Block, Body, attrs_schema};
use crate::command::resolve_dir;
use crate::error::{At, Result, diag_error, pos_err};
use crate::gohcl::{Decoded, Spec, Ty, decode_body, opt, req};
use crate::load::{Loader, Probes, Runnable};
use crate::model::{
    CommandDefaults, Config, Container, Instance, Kind, Mount, Spec as RunSpec, UnsetMount, Volume,
};
use crate::runspec;
use doze_hcl::Value;
use doze_hcl::decode::Schema;
use doze_hcl::value::quote::go_quote;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// The block's words.
pub mod words {
    pub const BLOCK: &str = "container";
    pub const IMAGE: &str = "image";
    /// Also `port "<name>" { port = … }`, for each port beside it ([`crate::container_ports`]).
    pub const PORT: &str = "port";
    /// Where doze fronts it on this machine when that is not `port` (names off, a taken or privileged number).
    pub const HOST_PORT: &str = "host_port";
    pub const ENV: &str = "env";
    pub const ENV_FILE: &str = "env_file";
    pub const COMMAND: &str = "command";
    pub const ENTRYPOINT: &str = "entrypoint";
    pub const READY: &str = "ready";
    pub const READY_TIMEOUT: &str = "ready_timeout";
    /// How long it gets to stop before it is killed: its image's own, or ten seconds, without one.
    pub const STOP_TIMEOUT: &str = "stop_timeout";
    pub const SLEEP: &str = "sleep";
    pub const PLATFORM: &str = "platform";
    pub const USER: &str = "user";
    pub const WORKDIR: &str = "workdir";
    pub const TRUST_DOZE_CA: &str = "trust_doze_ca";
    /// A small init as the container's first process, so a stop (each sleep) ends it cleanly.
    pub const INIT: &str = "init";
    /// One container for every project that says the same name (`crate::shared`).
    pub const SHARED: &str = "shared";
    /// That name; left out, it is made from the image.
    pub const SHARED_NAME: &str = "shared_name";
    /// `volume "<name>" { path = … }`.
    pub const VOLUME: &str = "volume";
    /// `mount { source = …, path = … }`.
    pub const MOUNT: &str = "mount";
    pub const PATH: &str = "path";
    pub const SOURCE: &str = "source";
    pub const READ_ONLY: &str = "read_only";
    /// The folder of a `mount` is made when it is not there.
    pub const CREATE: &str = "create";
}

use words as w;

/// The engine type a container instance has (a module's is its module's, an app's `process`).
pub const CONTAINER_ENGINE: &str = "containers";

static CONTAINER: Spec = Spec {
    attrs: &[
        req(w::IMAGE, Ty::Str),
        opt(w::PORT, Ty::Int),
        opt(w::HOST_PORT, Ty::Int),
        opt(crate::protocol::WORD, Ty::Str),
        opt(w::ENV, Ty::StrMap),
        opt(w::ENV_FILE, Ty::Str),
        opt(w::COMMAND, Ty::StrList),
        opt(w::ENTRYPOINT, Ty::StrList),
        opt(w::READY, Ty::Any),
        opt(w::READY_TIMEOUT, Ty::Str),
        opt(w::STOP_TIMEOUT, Ty::Str),
        opt(w::SLEEP, Ty::Str),
        opt(w::PLATFORM, Ty::Str),
        opt(w::USER, Ty::Str),
        opt(w::WORKDIR, Ty::Str),
        opt(w::TRUST_DOZE_CA, Ty::Bool),
        opt(w::INIT, Ty::Bool),
        opt(crate::url::WORD, Ty::Str),
    ],
    blocks: &[],
    remain: false,
};

static VOLUME: Spec = Spec {
    attrs: &[req(w::PATH, Ty::Str), opt(w::READ_ONLY, Ty::Bool)],
    blocks: &[],
    remain: false,
};

static MOUNT: Spec = Spec {
    attrs: &[
        req(w::SOURCE, Ty::Str),
        req(w::PATH, Ty::Str),
        opt(w::READ_ONLY, Ty::Bool),
        opt(w::CREATE, Ty::Bool),
    ],
    blocks: &[],
    remain: false,
};

/// What a person may write that a container does not take, and why.
const NOT_HERE: [(&str, &str); 3] = [
    (
        "ports",
        "write the main one as port = 5672, and each other as a block with a name: port \"web\" { port = 15672 }",
    ),
    (
        "run",
        "a container runs its image: write image = \"…\" (and command = [\"…\"] to change what it runs)",
    ),
    (
        "dir",
        "a container has no folder on this machine: set workdir for the folder inside it",
    ),
];

impl<'a> Loader<'a, '_> {
    /// The container `r` declared, as an instance; `rest` is its body without `after`.
    pub(crate) fn container(
        &self,
        cfg: &Config,
        r: &Runnable<'a>,
        rest: &Body<'a>,
    ) -> Result<Instance> {
        let what = crate::model::title(Kind::Container, "", &r.name);
        self.refuse_container_args(&what, rest)?;
        let nested = Schema::default()
            .block(w::VOLUME, &["name"])
            .block(w::MOUNT, &[])
            .block(w::PORT, &["name"]);
        let (inner, body, ds) = rest.partial_content(&nested);
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let (raw, ds) = self.in_ctx(r.stamp.as_ref(), Probes::Outer, |ctx| {
            // References read as the container reaches them, from inside the engine's VM.
            let vm = crate::container_vm::seen_from_vm(ctx);
            decode_body(&body, &ctx.child(vm), &CONTAINER)
        });
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let base = self.base_dir(&r.def);
        let fail = |e: String| pos_err(self.files, &r.def, format!("{what}: {e}"), "");
        let (port, inside, protocol) = cfg
            .declared_container(&r.name)
            .map_or((0, 0, Default::default()), |c| {
                (c.port, c.inside, c.protocol)
            });
        if inside == 0 && port > 0 {
            return Err(fail(
                "host_port is where doze fronts the container's `port`: give it a port too".into(),
            ));
        }
        // As an app's: with the stack's base folder. What a mount names stays relative to the file that names it.
        let mut c = settings(&raw, &self.work_base(cfg, &r.def), port).map_err(fail)?;
        c.port = inside;
        apply_defaults(&mut c, &cfg.defaults.commands, rest);
        // The `port` blocks were read with the declaration.
        for b in inner.blocks.iter().filter(|b| b.ty != w::PORT) {
            self.nested(r, b, &base, &mut c, &what)?;
        }
        Ok(Instance {
            kind: Some(Kind::Container),
            ty: CONTAINER_ENGINE.into(),
            name: r.name.clone(),
            port,
            protocol,
            ports: crate::container_ports::declared(cfg, &r.name),
            sleep: c.sleep,
            spec: RunSpec::Container(Box::new(c)),
            ..Instance::default()
        })
    }

    fn refuse_container_args(&self, what: &str, rest: &Body<'a>) -> Result<()> {
        let names: Vec<&str> = NOT_HERE.iter().map(|(n, _)| *n).collect();
        let (gone, _, _) = rest.partial_content(&attrs_schema(&names));
        for (arg, why) in NOT_HERE {
            if let Some(a) = gone.attr(arg) {
                return Err(pos_err(
                    self.files,
                    &At::new(a.file, a.name_range),
                    format!("{what}: `{arg}` is not an argument of a container"),
                    why,
                ));
            }
        }
        Ok(())
    }

    /// Every project that uses a shared container mounts one folder: `source` says which wherever it is written.
    fn whole_path(&self, b: &Block<'a>, source: &str, what: &str) -> Result<()> {
        if Path::new(source).is_absolute() {
            return Ok(());
        }
        Err(pos_err(
            self.files,
            &b.def,
            format!(
                "{what}: mount: {} is a folder of this project",
                go_quote(source)
            ),
            "another project that uses the shared container has another folder: write the whole path, or use a volume",
        ))
    }

    /// One `volume` or `mount` block, added to `c`.
    fn nested(
        &self,
        r: &Runnable<'a>,
        b: &Block<'a>,
        base: &str,
        c: &mut Container,
        what: &str,
    ) -> Result<()> {
        let spec = if b.ty == w::VOLUME { &VOLUME } else { &MOUNT };
        let (raw, ds) = self.in_ctx(r.stamp.as_ref(), Probes::No, |ctx| {
            decode_body(&b.body, ctx, spec)
        });
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let fail = |e: String| pos_err(self.files, &b.def, format!("{what}: {e}"), "");
        let path = raw.str(w::PATH);
        if !path.starts_with('/') {
            return Err(pos_err(
                self.files,
                &b.def,
                format!(
                    "{what}: path = {} is not a path inside the container",
                    go_quote(&path)
                ),
                "write the folder as the image sees it, from the root: path = \"/data\"",
            ));
        }
        if let Some(seen) = taken(c, &path) {
            return Err(fail(format!("{path} is already {seen}")));
        }
        let read_only = raw.bool(w::READ_ONLY);
        if b.ty == w::VOLUME {
            let name = b.label(0).to_owned();
            if !volume_name(&name) {
                return Err(fail(format!(
                    "volume {}: a volume's name is letters, digits, `-`, `_` and `.`, starting with a letter or digit",
                    go_quote(&name)
                )));
            }
            if c.volumes.iter().any(|v| v.name == name) {
                return Err(fail(format!(
                    "volume {} is declared twice",
                    go_quote(&name)
                )));
            }
            c.volumes.push(Volume {
                name,
                path,
                read_only,
            });
        } else {
            let source = raw.str(w::SOURCE);
            if source.trim().is_empty() {
                return Err(fail("mount: source must not be empty".into()));
            }
            if r.shared.is_some() {
                self.whole_path(b, &source, what)?;
            }
            let there = self.opts.host.abs(Path::new(&resolve_dir(base, &source)));
            // A folder that is there is meant, whatever its name.
            match crate::unset::stood_in(&source).filter(|_| !there.exists()) {
                Some(variable) => c.unset_mounts.push(UnsetMount {
                    variable: variable.to_owned(),
                    path,
                }),
                None => c.mounts.push(Mount {
                    source: resolve_dir(base, &source),
                    path,
                    read_only,
                    create: raw.bool(w::CREATE),
                }),
            }
        }
        Ok(())
    }
}

/// The block's own arguments.
fn settings(raw: &Decoded<'_>, base: &str, port: u16) -> std::result::Result<Container, String> {
    let image = raw.str(w::IMAGE);
    check_image(&image)?;
    let ready = runspec::parse_ready(&raw.any(w::READY))?;
    if let Some(p) = ready.as_ref().filter(|p| p.needs_port() && port == 0) {
        return Err(format!("ready = {}(…) needs a `port` to probe", p.kind));
    }
    let env_file = raw.str(w::ENV_FILE);
    Ok(Container {
        image,
        port: 0,
        env: raw.map(w::ENV),
        env_file: if env_file.is_empty() {
            String::new()
        } else {
            resolve_dir(base, &env_file)
        },
        command: argv(raw, w::COMMAND)?,
        entrypoint: argv(raw, w::ENTRYPOINT)?,
        ready,
        ready_timeout: Some(raw.str(w::READY_TIMEOUT))
            .filter(|said| !said.is_empty())
            .map(|said| runspec::parse_ready_timeout(&said))
            .transpose()?,
        stop_timeout: runspec::parse_stop_timeout(&raw.str(w::STOP_TIMEOUT))?,
        sleep: runspec::parse_sleep(&raw.str(w::SLEEP))?,
        platform: checked(raw.str(w::PLATFORM), check_platform)?,
        user: raw.str(w::USER),
        workdir: checked(raw.str(w::WORKDIR), check_workdir)?,
        // On unless the block says otherwise (the brief: stack containers trust doze's root by default).
        trust_doze_ca: !raw.fields.contains_key(w::TRUST_DOZE_CA) || raw.bool(w::TRUST_DOZE_CA),
        // On unless the block says otherwise: a program run as the first process ignores SIGTERM, so every sleep
        // would wait out the grace and kill it (busybox httpd: "killed (137)" after 10 s).
        init: !raw.fields.contains_key(w::INIT) || raw.bool(w::INIT),
        host_port: raw.fields.contains_key(w::HOST_PORT),
        volumes: Vec::new(),
        mounts: Vec::new(),
        unset_mounts: Vec::new(),
    })
}

/// The stack's `defaults` where the block did not say: `ready_timeout`, and `env` key by key with the block's value
/// winning. A container has no `restart`, so `defaults.restart` does not reach it; its `sleep` default is the
/// stack's idle time, which the engine applies to any block with no sleep of its own.
fn apply_defaults(c: &mut Container, d: &CommandDefaults, body: &Body<'_>) {
    let (own, _, _) = body.partial_content(&attrs_schema(&[w::READY_TIMEOUT]));
    if own.attr(w::READY_TIMEOUT).is_none() && d.ready_timeout > Duration::ZERO {
        c.ready_timeout = Some(d.ready_timeout);
    }
    for (k, v) in &d.env {
        c.env.entry(k.clone()).or_insert_with(|| v.clone());
    }
}

/// A program and its arguments, no shell: unset is the image's, an empty list is refused.
fn argv(raw: &Decoded<'_>, name: &str) -> std::result::Result<Option<Vec<String>>, String> {
    if !raw.fields.contains_key(name) {
        return Ok(None);
    }
    let l = raw.list(name);
    if l.is_empty() {
        return Err(format!(
            "{name} = []: leave {name} out to keep the image's, or give the program and its arguments"
        ));
    }
    Ok(Some(l))
}

fn checked(
    s: String,
    check: fn(&str) -> std::result::Result<(), String>,
) -> std::result::Result<String, String> {
    check(&s).map(|()| s)
}

pub(crate) fn check_image(s: &str) -> std::result::Result<(), String> {
    if !s.is_empty() && !s.chars().any(char::is_whitespace) {
        return Ok(());
    }
    Err(format!(
        "image = {}: want an image such as \"postgres:17\" or \"ghcr.io/org/app@sha256:…\"",
        go_quote(s)
    ))
}

pub(crate) fn check_platform(s: &str) -> std::result::Result<(), String> {
    match s {
        "" | "linux/amd64" | "linux/arm64" => Ok(()),
        _ => Err(format!(
            "platform = {}: want \"linux/amd64\" or \"linux/arm64\"",
            go_quote(s)
        )),
    }
}

pub(crate) fn check_workdir(s: &str) -> std::result::Result<(), String> {
    if s.is_empty() || s.starts_with('/') {
        return Ok(());
    }
    Err(format!(
        "workdir = {}: want a folder inside the container, from the root (\"/app\")",
        go_quote(s)
    ))
}

/// What already holds `path` in the container, if something does.
fn taken(c: &Container, path: &str) -> Option<String> {
    let same = |p: &str| p.trim_end_matches('/') == path.trim_end_matches('/');
    c.volumes
        .iter()
        .find(|v| same(&v.path))
        .map(|v| format!("volume {}'s path", go_quote(&v.name)))
        .or_else(|| {
            c.mounts
                .iter()
                .find(|m| same(&m.path))
                .map(|m| format!("where {} is mounted", m.source))
        })
}

/// The engine's rule for a volume's name: `[a-zA-Z0-9][a-zA-Z0-9_.-]*`.
pub(crate) fn volume_name(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && cs.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `container.<name>.*` for every other block: as a service's, and its `url` when it has a port (the one its block
/// writes, else `http://` and its address). A shared one is where it was told to be, and has no `data`: that is in no
/// folder of this stack.
pub(crate) fn published(cfg: &Config) -> BTreeMap<String, Value> {
    let s = Value::string;
    let each = cfg.containers.iter();
    each.map(|c| {
        let own = if cfg.defaults.names {
            cfg.domain_for(&c.name)
        } else {
            "127.0.0.1".into()
        };
        let address = if c.shared.is_some() {
            c.address.clone()
        } else if c.port == 0 {
            String::new()
        } else {
            join_host_port(&own, &c.port.to_string())
        };
        let ports = crate::container_ports::published(c, &own);
        let (host, port) = match crate::url::reached_at(&address) {
            Some((host, port)) if c.shared.is_some() => (host, port.parse().unwrap_or(c.port)),
            _ => (own, c.port),
        };
        // The block's own `url` first. Without one, a UDP port speaks no http: its `url` is empty, as for any
        // port that is not http.
        let url = if !c.url.is_empty() {
            crate::url::at(&c.url, &address)
        } else if c.port == 0 || c.protocol.udp() {
            String::new()
        } else {
            format!("http://{address}")
        };
        let mut attrs = BTreeMap::from([
            ("name".to_owned(), s(&c.name)),
            ("address".to_owned(), s(&address)),
            ("host".to_owned(), s(&host)),
            ("port".to_owned(), Value::int(i64::from(port))),
            ("url".to_owned(), s(&url)),
            ("ports".to_owned(), ports),
        ]);
        if c.shared.is_none() {
            attrs.insert("data".to_owned(), s(&cfg.cluster_dir(&c.name)));
        }
        (c.name.clone(), Value::Object(attrs))
    })
    .keyed()
}

#[cfg(test)]
mod tests {
    use super::volume_name;

    #[test]
    fn a_volume_name_is_what_the_engine_takes() {
        for ok in ["data", "meili_data", "a.b-c", "0x"] {
            assert!(volume_name(ok), "{ok}");
        }
        for bad in ["", "-x", "_x", "a b", "a/b", "é"] {
            assert!(!volume_name(bad), "{bad}");
        }
    }
}
