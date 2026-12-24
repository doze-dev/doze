//! `service` and `task` blocks: declared by name first, published to every other block, and
//! decoded once every module and app is (Go's `runnable.go`).

use crate::attrs::join_host_port;
use crate::body::{Block, Body, attrs_schema};
use crate::command::{apply_defaults, command_config, resolve_paths};
use crate::defaults::parse_restart;
use crate::deps::{parse_after, portless_url, resolve, self_reference};
use crate::error::{At, Error, Result, diag_error, pos_err};
use crate::eval::decode_int;
use crate::foreach::stamps;
use crate::gohcl::{Decoded, Spec, Ty, decode_body, opt, req};
use crate::load::{Declared, Loader, Probes, Runnable};
use crate::model::{
    Command, Condition, Config, ContainerDecl, Instance, Kind, Ref, ServiceDecl, Spec as RunSpec,
    TaskDecl, title,
};
use crate::refs::referenced;
use crate::runcmd::{boot_edges, command_instance, parse_download, task};
use crate::runspec;
use doze_hcl::Value;
use doze_hcl::value::quote::go_quote;
use std::collections::BTreeMap;

static SERVICE: Spec = Spec {
    attrs: &[
        req("run", Ty::Str),
        opt("dir", Ty::Str),
        opt("port", Ty::Int),
        opt(crate::protocol::WORD, Ty::Str),
        opt("env", Ty::StrMap),
        opt("env_file", Ty::Str),
        opt("download", Ty::Any),
        opt("setup", Ty::Any),
        opt("on_ready", Ty::Any),
        opt("stop", Ty::Any),
        opt("ready", Ty::Any),
        opt("ready_timeout", Ty::Str),
        opt("sleep", Ty::Str),
        opt("console", Ty::Str),
        opt(crate::url::WORD, Ty::Str),
    ],
    blocks: &[("restart", &crate::command::RESTART)],
    remain: false,
};

static TASK: Spec = Spec {
    attrs: &[
        req("run", Ty::Str),
        opt("dir", Ty::Str),
        opt("env", Ty::StrMap),
        opt("env_file", Ty::Str),
        opt("inputs", Ty::StrList),
        opt("outputs", Ty::StrList),
        opt("manual", Ty::Bool),
    ],
    blocks: &[],
    remain: false,
};

/// A body without `after`, what `after` names, what the body references, and `after`'s waits.
type Split<'a> = (
    Body<'a>,
    Vec<Ref>,
    Vec<Ref>,
    BTreeMap<String, Condition>,
    crate::quotes::Quotes,
);

impl<'a> Loader<'a, '_> {
    /// Go's `declareRunnable`: a service's or task's name (and a service's port), per stamp.
    pub(crate) fn declare_runnable(&mut self, cfg: &mut Config, block: &Block<'a>) -> Result<()> {
        let files = self.files;
        let label = block.label(0);
        let kind = match block.ty {
            "task" => Kind::Task,
            crate::container::words::BLOCK => Kind::Container,
            _ => Kind::Service,
        };
        let mut meta = vec!["count", "for_each", "enabled", "depends_on"];
        let mut shared = None;
        if kind == Kind::Container {
            // First, as such a block has none of the others.
            shared = self.shared_image(block)?;
            meta.push(crate::container::words::SHARED);
        }
        let (m, body, ds) = block.body.partial_content(&attrs_schema(&meta));
        if ds.has_errors() {
            return Err(diag_error(files, ds));
        }
        if let Some(a) = m.attr("depends_on") {
            return Err(pos_err(
                files,
                &At::new(a.file, a.name_range),
                "`depends_on` is now `after`",
                "write: after = [module.db, started(app.api)]: a bare reference waits until it is ready; started(…) until it runs",
            ));
        }
        let what = title(kind, "", label);
        if m.attr("count").is_some() && m.attr("for_each").is_some() {
            return Err(pos_err(
                files,
                &block.def,
                format!("{what}: set either count or for_each, not both"),
                "",
            ));
        }
        let enabled = self.enabled(m.attr("enabled"), &what)?;
        let stamps = self.in_ctx(None, Probes::No, |ctx| {
            stamps(files, m.attr("count"), m.attr("for_each"), ctx)
        })?;
        for st in stamps {
            let name = st.name(label);
            self.claim_name(&title(kind, "", &name), &name, &block.def)?;
            let run = Runnable {
                name: name.clone(),
                kind,
                def: block.def.clone(),
                body: body.clone(),
                stamp: st.vars.clone(),
                enabled,
                waits: BTreeMap::new(),
            };
            match &shared {
                Some(image) => cfg.containers.push(ContainerDecl {
                    name,
                    shared: Some(image.clone()),
                    ..ContainerDecl::default()
                }),
                None => self.declare_own(cfg, &run, name)?,
            }
            self.runnables.push(run);
        }
        Ok(())
    }

    /// What is known by name of a block this stack runs itself: its port and its `url`, before any block is read.
    fn declare_own(&mut self, cfg: &mut Config, run: &Runnable<'a>, name: String) -> Result<()> {
        match run.kind {
            Kind::Task => cfg.tasks.push(TaskDecl {
                name,
                ..TaskDecl::default()
            }),
            Kind::Container => cfg
                .containers
                .push(self.container_decl(&run.body, run, name)?),
            _ => {
                let port = self.service_port(&run.body, run, &name)?;
                cfg.services.push(ServiceDecl {
                    url: self.url_attr(&run.body, run, &name, port)?,
                    name,
                    port,
                    ..ServiceDecl::default()
                });
            }
        }
        Ok(())
    }

    pub(crate) fn service_port(
        &self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        name: &str,
    ) -> Result<u16> {
        self.port_attr(body, run, name, "port")
    }

    /// A port argument (`port`, a container's `host_port`): 0 when unset.
    pub(crate) fn port_attr(
        &self,
        body: &Body<'a>,
        run: &Runnable<'a>,
        name: &str,
        attr: &str,
    ) -> Result<u16> {
        let (head, _, _) = body.partial_content(&attrs_schema(&[attr]));
        let Some(a) = head.attr(attr) else {
            return Ok(0);
        };
        let p = self
            .in_ctx(run.stamp.as_ref(), Probes::No, |ctx| decode_int(a, ctx))
            .map_err(|ds| diag_error(self.files, ds))?;
        u16::try_from(p).ok().filter(|p| *p >= 1).ok_or_else(|| {
            pos_err(
                self.files,
                &At::new(a.file, a.range),
                format!("{}: {attr} {p} is out of range", title(run.kind, "", name)),
                "a port must be between 1 and 65535",
            )
        })
    }

    /// Go's `publishRunnables`: `service.<name>.*` and `task.<name>.*` for every other block.
    pub(crate) fn publish_runnables(&mut self, cfg: &Config) {
        let s = Value::string;
        let mut services = BTreeMap::new();
        for sv in &cfg.services {
            let host = if cfg.defaults.names {
                cfg.domain_for(&sv.name)
            } else {
                "127.0.0.1".into()
            };
            let address = if sv.port == 0 {
                String::new()
            } else {
                join_host_port(&host, &sv.port.to_string())
            };
            let mut attrs = BTreeMap::from([
                ("name".to_owned(), s(&sv.name)),
                ("address".to_owned(), s(&address)),
                ("host".to_owned(), s(&host)),
                ("port".to_owned(), Value::int(i64::from(sv.port))),
                ("data".to_owned(), s(&cfg.cluster_dir(&sv.name))),
            ]);
            // Only a service that writes a `url` has one: doze does not guess what a service's port speaks.
            if !sv.url.is_empty() {
                let url = crate::url::at(&sv.url, &address);
                attrs.insert(crate::url::WORD.to_owned(), s(&url));
            }
            services.insert(sv.name.clone(), Value::Object(attrs));
        }
        let tasks = cfg
            .tasks
            .iter()
            .map(|t| {
                (
                    t.name.clone(),
                    Value::Object(BTreeMap::from([("name".to_owned(), s(&t.name))])),
                )
            })
            .collect();
        self.set_var("service", Value::Object(services));
        self.set_var(
            crate::container::words::BLOCK,
            Value::Object(crate::container::published(cfg)),
        );
        self.set_var("task", Value::Object(tasks));
    }

    pub(crate) fn decode_runnables(&mut self, cfg: &mut Config, known: &Declared) -> Result<()> {
        for kind in [Kind::Service, Kind::Task, Kind::Container] {
            for i in 0..self.runnables.len() {
                if self.runnables.get(i).is_some_and(|r| r.kind == kind) {
                    self.decode_runnable(cfg, i, known)?;
                }
            }
        }
        Ok(())
    }

    /// Go's `splitAfter`: the body without `after`, `after`'s references, and the body's own.
    fn split_after(&self, cfg: &Config, r: &Runnable<'a>, known: &Declared) -> Result<Split<'a>> {
        let files = self.files;
        let (meta, rest, ds) = r.body.partial_content(&attrs_schema(&["after"]));
        if ds.has_errors() {
            return Err(diag_error(files, ds));
        }
        let (after, waits) = match meta.attr("after") {
            Some(a) => parse_after(files, a, known)?,
            None => (Vec::new(), BTreeMap::new()),
        };
        let mut quotes = crate::quotes::Quotes::new();
        let mut refs = Vec::new();
        let file = rest.file_name().to_owned();
        for t in referenced(&rest) {
            let Some(rf) = resolve(files, known, &file, &t)? else {
                continue;
            };
            if rf.name == r.name {
                return Err(self_reference(
                    files,
                    &format!("{} {}", rf.kind.as_str(), go_quote(&r.name)),
                    &file,
                    &t,
                ));
            }
            portless_url(files, cfg, &file, &rf, &t)?;
            crate::quotes::reference(&mut quotes, files, &file, &t, &rf);
            refs.push(rf);
        }
        if let Some(a) = meta.attr("after") {
            crate::quotes::after(&mut quotes, a, &after);
        }
        Ok((rest, after, refs, waits, quotes))
    }

    /// Arguments a service or task does not take that a person reaches for, refused with where they went.
    fn refuse_args(&self, kind: Kind, what: &str, rest: &Body<'a>) -> Result<()> {
        if kind == Kind::Service {
            let (gone, _, _) = rest.partial_content(&attrs_schema(&["front", "logs"]));
            for arg in ["front", "logs"] {
                if let Some(a) = gone.attr(arg) {
                    return Err(pos_err(
                        self.files,
                        &At::new(a.file, a.name_range),
                        format!(
                            "{what}: `{arg}` is no longer an argument: it was never acted on; delete it"
                        ),
                        "",
                    ));
                }
            }
        }
        // Said the way a module block's are (`validate::check_domains`), not as an unknown argument: a person reaching
        // for their own hostname on a service or a task should learn where it goes.
        let (own, _, _) = rest.partial_content(&attrs_schema(&["domains", "cert", "key"]));
        for arg in ["domains", "cert", "key"] {
            if let Some(a) = own.attr(arg) {
                let why = match kind {
                    Kind::Service => "a service is reached by its doze name",
                    Kind::Container => "a container is reached by its doze name",
                    _ => "a task runs to an end and serves nothing",
                };
                return Err(pos_err(
                    self.files,
                    &At::new(a.file, a.name_range),
                    format!("{what}: `{arg}` is for app blocks; {why}"),
                    "",
                ));
            }
        }
        Ok(())
    }

    fn decode_runnable(&mut self, cfg: &mut Config, i: usize, known: &Declared) -> Result<()> {
        let Some(r) = self.runnables.get(i) else {
            return Ok(());
        };
        let (rest, after, refs, waits, quotes) = self.split_after(cfg, r, known)?;
        let (stamp, vm) = (r.stamp.clone(), r.kind == Kind::Container);
        let shown = self.note_secrets(&rest, stamp.as_ref(), vm);
        let Some(r) = self.runnables.get(i) else {
            return Ok(());
        };
        let what = title(r.kind, "", &r.name);
        self.refuse_args(r.kind, &what, &rest)?;
        if r.kind == Kind::Container {
            let decl = cfg.declared_container(&r.name).cloned().unwrap_or_default();
            let mut inst = match decl.shared {
                Some(image) => crate::shared::instance(&r.name, image),
                None => self.container(cfg, r, &rest)?,
            };
            inst.url = decl.url;
            inst.deps = boot_edges(&r.name, &refs, &after, &waits);
            (inst.enabled, inst.after, inst.refs, inst.index) =
                (r.enabled, after, refs, cfg.instances.len());
            (inst.quotes, inst.shown) = (quotes, shown);
            if let Some(r) = self.runnables.get_mut(i) {
                r.waits = waits;
            }
            cfg.instances.push(inst);
            return Ok(());
        }
        let spec = if r.kind == Kind::Service {
            &SERVICE
        } else {
            &TASK
        };
        let (raw, ds) = self.in_ctx(r.stamp.as_ref(), Probes::Outer, |ctx| {
            decode_body(&rest, ctx, spec)
        });
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        let fail = |e: String| pos_err(self.files, &r.def, format!("{what}: {e}"), "");
        if raw.str("run").trim().is_empty() {
            return Err(fail("`run` must not be empty".into()));
        }
        let base = self.work_base(cfg, &r.def);
        let (name, enabled, body) = (r.name.clone(), r.enabled, r.body.clone());
        let mut inst = if r.kind == Kind::Service {
            self.service(cfg, &raw, &base, &name, (&after, &refs))
                .map_err(fail)?
        } else {
            task(cfg, &raw, &base, &name, (&after, &refs))
                .map_err(|e| Error::msg(format!("{what}: {e}")))?
        };
        if let RunSpec::Command(c) = &mut inst.spec {
            apply_defaults(c, &cfg.defaults.commands, &body);
        }
        inst.deps = boot_edges(&name, &refs, &after, &waits);
        (inst.enabled, inst.after, inst.refs, inst.index) =
            (enabled, after, refs, cfg.instances.len());
        (inst.quotes, inst.shown) = (quotes, shown);
        if let Some(r) = self.runnables.get_mut(i) {
            r.waits = waits;
        }
        cfg.instances.push(inst);
        Ok(())
    }

    fn service(
        &self,
        cfg: &mut Config,
        raw: &Decoded<'a>,
        base: &str,
        name: &str,
        (after, refs): (&[Ref], &[Ref]),
    ) -> std::result::Result<Instance, String> {
        let (dir, env_file) = resolve_paths(base, &raw.str("dir"), &raw.str("env_file"));
        let (port, url) = cfg
            .service(name)
            .map_or((0, String::new()), |s| (s.port, s.url.clone()));
        let c = Command {
            run: raw.str("run"),
            env: raw.map("env"),
            dir,
            dir_set: !raw.str("dir").is_empty(),
            console: raw.formed("console"),
            env_file,
            download: download(raw)?,
            setup: runspec::steps("setup", &raw.any("setup"))?,
            on_ready: runspec::steps("on_ready", &raw.any("on_ready"))?,
            stop: runspec::steps("stop", &raw.any("stop"))?,
            ready: runspec::parse_ready(&raw.any("ready"))?,
            service: true,
            ..Command::default()
        };
        if let Some(p) = c.ready.as_ref().filter(|p| p.needs_port() && port == 0) {
            return Err(format!("ready = {}(…) needs a `port` to probe", p.kind));
        }
        let mut c = Command {
            ready_timeout: runspec::parse_ready_timeout(&raw.formed("ready_timeout"))?,
            sleep: runspec::parse_sleep(&raw.formed("sleep"))?,
            ..c
        };
        runspec::check_console(&c.console)?;
        let r = raw.blocks.get("restart");
        let restart = parse_restart(
            &r.map(|r| r.formed("policy")).unwrap_or_default(),
            &r.map(|r| r.formed("backoff")).unwrap_or_default(),
            r.map_or(0, |r| r.int("max_retries")),
        )?;
        c.restart = restart.clone();
        let decl = ServiceDecl {
            name: name.to_owned(),
            run: c.run.clone(),
            dir: c.dir.clone(),
            port,
            dir_set: c.dir_set,
            env: c.env.clone(),
            env_file: c.env_file.clone(),
            download: c.download.clone(),
            setup: c.setup.clone(),
            on_ready: c.on_ready.clone(),
            stop: c.stop.clone(),
            ready: c.ready.clone(),
            ready_timeout: c.ready_timeout,
            restart: restart.clone(),
            sleep: c.sleep,
            console: c.console.clone(),
            url: url.clone(),
            after: after.to_vec(),
            refs: refs.to_vec(),
        };
        if let Some(s) = cfg.services.iter_mut().find(|s| s.name == name) {
            *s = decl;
        }
        let c = command_config(c, &restart, name, port)?;
        let what = title(Kind::Service, "", name);
        let protocol =
            crate::protocol::parse(&raw.formed(crate::protocol::WORD), Kind::Service, &what)?;
        Ok(Instance {
            protocol,
            url,
            ..command_instance(Kind::Service, name, port, c)
        })
    }
}

/// A service's `download`; none while it reads a value nobody has answered for.
fn download(raw: &Decoded<'_>) -> std::result::Result<BTreeMap<String, String>, String> {
    if raw.stands_in("download") {
        return Ok(BTreeMap::new());
    }
    parse_download(&raw.any("download"))
}
