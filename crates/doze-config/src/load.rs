//! The load: files to a validated [`Config`] (Go's `load`, `loadFiles` and `buildConfig`).

use crate::body::{Block, Body};
use crate::dotenv::DotEnv;
use crate::error::{At, Error, Result, diag_error, pos_err};
use crate::eval::decode_string;
use crate::files::{Files, path_string};
use crate::host::Host;
use crate::model::{Condition, Config, DEFAULT_IDLE, DEFAULT_LISTEN, Kind};
use crate::modules::{ModuleInfo, Modules};
use crate::shares::Shares;
use crate::{defaults, kinds, overrides, paths, validate, vars};
use doze_hcl::Value;
use doze_hcl::decode::{Attr, BodyRef, Schema};
use doze_hcl::eval::Context;
use doze_hcl::function::Functions;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// Where a context sees the probe functions (`tcp()`, `http(…)`…), as Go nests its scopes: a
/// function name is suggested from the innermost scope's functions only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Probes {
    /// None: the stack's own context, or a `count`/`for_each` stamp of it.
    No,
    /// Outside the stamp (a service's or task's body: Go's `decodeRunnables` scope).
    Outer,
    /// Inside the stamp (an app's body: the command engine's `DecodeConfig` scope).
    Inner,
}

/// What a load is given besides the path.
pub struct Options<'a> {
    pub host: &'a dyn Host,
    pub modules: &'a dyn Modules,
    /// `--var name=value`.
    pub vars: BTreeMap<String, String>,
    /// This doze's version, for `doze = ">= x"` ("dev" never needs newer).
    pub version: String,
    /// Who answers for the containers projects share (`shared = true`).
    pub shares: &'a dyn Shares,
}

impl std::fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("vars", &self.vars)
            .field("version", &self.version)
            .finish()
    }
}

/// A module or app block, declared and waiting for its body to be decoded.
#[derive(Debug)]
pub(crate) struct Pending<'a> {
    pub idx: usize,
    /// The module (or, for an app, a stand-in); `None` for a module in the shape pass.
    pub module: Option<ModuleInfo>,
    /// The body without the meta-arguments (references are read from it).
    pub body: Body<'a>,
    /// The body without the arguments every block has: what the module or app decodes.
    pub remain: Body<'a>,
    pub stamp: Option<BTreeMap<String, Value>>,
    pub explicit: BTreeMap<String, Condition>,
    pub depends_on: Option<Attr<'a>>,
    pub after: Option<Attr<'a>>,
    pub def: At,
    pub sleep_at: Option<At>,
    pub base_dir: String,
}

/// A service or task block, declared.
#[derive(Debug)]
pub(crate) struct Runnable<'a> {
    pub name: String,
    pub kind: Kind,
    pub def: At,
    pub body: Body<'a>,
    pub stamp: Option<BTreeMap<String, Value>>,
    pub enabled: bool,
    pub waits: BTreeMap<String, Condition>,
    /// The name a container is shared under (`shared = true`).
    pub shared: Option<String>,
}

/// Every declared name and its kind, and the declared module types (Go's `declared`).
#[derive(Debug, Default)]
pub(crate) struct Declared {
    pub kind: BTreeMap<String, Kind>,
    pub module_types: BTreeSet<String>,
}

impl Declared {
    pub(crate) fn names(&self, kind: Kind) -> Vec<String> {
        self.kind
            .iter()
            .filter(|(_, k)| **k == kind)
            .map(|(n, _)| n.clone())
            .collect()
    }
}

pub(crate) struct Loader<'a, 'f> {
    pub files: &'a Files,
    pub opts: &'a Options<'a>,
    pub shape: bool,
    pub funcs: &'f Functions,
    pub probes: &'f Functions,
    /// The project's `.env`, which `env()` reads after the environment.
    pub env: &'a DotEnv,
    /// The stack's context, kept and grown in place as blocks publish (never cloned per use).
    pub base: Context<'f>,
    pub decl_ranges: BTreeMap<String, At>,
    pub runnables: Vec<Runnable<'a>>,
    /// What must not be shown by an output that does not say so.
    pub secrets: crate::secrets::Secrets,
    /// The secrets' texts seen so far, for the messages of this load.
    pub shown: crate::shown::Shown,
}

impl std::fmt::Debug for Loader<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loader")
            .field("shape", &self.shape)
            .finish()
    }
}

impl<'a, 'f> Loader<'a, 'f> {
    pub(crate) fn new(
        files: &'a Files,
        opts: &'a Options<'a>,
        shape: bool,
        (funcs, env): (&'f Functions, &'a DotEnv),
        probes: &'f Functions,
    ) -> Loader<'a, 'f> {
        Loader {
            files,
            opts,
            shape,
            funcs,
            probes,
            env,
            base: Context::new(BTreeMap::new(), Some(funcs)),
            decl_ranges: BTreeMap::new(),
            runnables: Vec::new(),
            secrets: crate::secrets::Secrets::default(),
            shown: crate::shown::Shown::default(),
        }
    }
}

impl<'a> Loader<'a, '_> {
    /// Runs `f` in the stack's context, inside a `count`/`for_each` stamp if any, with the probe
    /// functions if `probes`.
    pub(crate) fn in_ctx<R>(
        &self,
        stamp: Option<&BTreeMap<String, Value>>,
        probes: Probes,
        f: impl FnOnce(&Context<'_>) -> R,
    ) -> R {
        let base = &self.base;
        match (probes, stamp) {
            (Probes::No, None) => f(base),
            (Probes::No, Some(s)) => f(&base.child(s.clone())),
            (Probes::Outer, s) => {
                let p = self.probe_scope(base);
                match s {
                    Some(s) => f(&p.child(s.clone())),
                    None => f(&p),
                }
            }
            (Probes::Inner, None) => f(&self.probe_scope(base)),
            (Probes::Inner, Some(s)) => {
                let st = base.child(s.clone());
                f(&self.probe_scope(&st))
            }
        }
    }

    /// A scope inside `c` whose own functions are the probes.
    fn probe_scope<'c>(&'c self, c: &'c Context<'c>) -> Context<'c> {
        let mut p = c.child(BTreeMap::new());
        p.functions = Some(self.probes);
        p
    }

    /// Publishes a root variable (`var`, `local`, `module`, …) to everything evaluated after.
    pub(crate) fn set_var(&mut self, name: &str, v: Value) {
        self.base
            .variables
            .get_or_insert_with(BTreeMap::new)
            .insert(name.to_owned(), v);
    }

    /// One entry of a published object (`module.<name>`).
    pub(crate) fn publish(&mut self, root: &str, name: &str, v: Value) {
        if let Some(Value::Object(m)) = self
            .base
            .variables
            .as_mut()
            .and_then(|vars| vars.get_mut(root))
        {
            m.insert(name.to_owned(), v);
        }
    }

    /// The folder of the file that declares a block, absolute.
    pub(crate) fn base_dir(&self, def: &At) -> String {
        paths::folder_of(self.opts.host, &def.file)
    }

    /// What a block's relative `dir`, and a container's `env_file`, are resolved against: the stack's `defaults.dir` if it has one,
    /// else the folder of the file that declares the block.
    pub(crate) fn work_base(&self, cfg: &Config, def: &At) -> String {
        if cfg.defaults.dir.is_empty() {
            self.base_dir(def)
        } else {
            cfg.defaults.dir.clone()
        }
    }
}

fn root_schema() -> Schema {
    ["home", "data_dir", "stack", "doze"]
        .iter()
        .fold(Schema::default(), |s, a| s.attr(a, false))
        .block("defaults", &[])
        .block("tls", &[])
        .block("variable", &["name"])
        .block("locals", &[])
        .block("output", &["name"])
        .block("module", &["type", "name"])
        .block("app", &["name"])
        .block("service", &["name"])
        .block("task", &["name"])
        .block(crate::container::words::BLOCK, &["name"])
}

/// Loads the stack at `path` (a doze.hcl, or a folder of `.hcl` files) and validates it.
pub fn load(path: &str, opts: &Options<'_>) -> Result<Config> {
    load_with(path, opts, false)
}

/// The offline pass (Go's `LoadShape`): everything that can be checked without a module.
pub fn load_shape(path: &str, opts: &Options<'_>) -> Result<Config> {
    load_with(path, opts, true)
}

fn load_with(path: &str, opts: &Options<'_>, shape: bool) -> Result<Config> {
    let (names, primary) = crate::files::gather(opts.host, path)?;
    let files = crate::files::read_all(opts.host, &names, &opts.version)?;
    let dir = paths::config_dir_of(opts.host, path);
    let (funcs, env) = functions(opts.host, &dir);
    let auto = vars::load_auto_vars(opts.host, &dir, &funcs)?;
    let (base, ov) = overrides::split(&files)?;
    let bodies = base
        .iter()
        .map(|f| BodyRef::file(&f.body, &f.src, &f.name))
        .collect();
    let input = Input {
        body: Body::new(BodyRef::merge(bodies)),
        ov: &ov,
        auto,
        funcs: &funcs,
        env: &env,
    };
    let mut cfg = build(&files, opts, shape, &primary, input)?;
    if !shape {
        validate::stack_name(&cfg)?;
        crate::clash::ports(&cfg, opts.modules)?;
        validate::networks(&cfg, opts.modules)?;
    }
    validate::app_domains(&cfg)?;
    validate::domains(&cfg)?;
    cfg.path = primary;
    Ok(cfg)
}

/// Go's `Parse` (and `ParseShape` when `shape`): one source, no siblings and no auto vars.
// fuzz:parser fuzz_load
pub fn parse(src: &str, filename: &str, opts: &Options<'_>, shape: bool) -> Result<Config> {
    let mut files = Files::default();
    files.push(filename, src, &opts.version)?;
    let f = files.files.first().ok_or_else(|| Error::msg("no file"))?;
    let body = Body::new(BodyRef::file(&f.body, &f.src, &f.name));
    let ov = overrides::Overrides::new();
    let (funcs, env) = functions(opts.host, &paths::config_dir_of(opts.host, filename));
    let input = Input {
        body,
        ov: &ov,
        auto: BTreeMap::new(),
        funcs: &funcs,
        env: &env,
    };
    build(&files, opts, shape, filename, input)
}

/// The merged body to read, the overrides to lay over it, the auto vars, and the functions expressions call with the
/// `.env` that `env()` among them reads.
struct Input<'a, 'o> {
    body: Body<'a>,
    ov: &'o overrides::Overrides<'a>,
    auto: BTreeMap<String, Value>,
    funcs: &'o Functions,
    env: &'o DotEnv,
}

/// doze.hcl's functions for a config in `dir`.
fn functions(host: &dyn Host, dir: &str) -> (Functions, Arc<DotEnv>) {
    let env = DotEnv::beside(host, dir);
    let funcs = doze_hcl::funcs::doze_functions_with_fallback(env.lookup(), env.fallback());
    (funcs, env)
}

fn build<'a>(
    files: &'a Files,
    opts: &'a Options<'a>,
    shape: bool,
    primary: &str,
    input: Input<'a, '_>,
) -> Result<Config> {
    let Input {
        body,
        ov,
        auto,
        funcs,
        env,
    } = input;
    kinds::check_doze_version(files, &opts.version)?;
    kinds::check_old_forms(files)?;
    let (mut content, ds) = body.content(&root_schema());
    if ds.has_errors() {
        return Err(diag_error(files, ds));
    }
    overrides::apply(files, ov, &mut content.blocks)?;
    let mut cfg = Config {
        listen: DEFAULT_LISTEN.into(),
        path: primary.into(),
        dir: path_string(
            &opts
                .host
                .abs(Path::new(&paths::config_dir_of(opts.host, primary))),
        ),
        ..Config::default()
    };
    cfg.defaults.idle_timeout = DEFAULT_IDLE;
    let probes = crate::runspec::functions();
    let mut l = Loader::new(files, opts, shape, (funcs, env), &probes);
    if let Err(e) = l.build(&mut cfg, content, auto) {
        return Err(l.shown.error(e));
    }
    cfg.places.blocks = std::mem::take(&mut l.decl_ranges);
    cfg.warnings.extend(env.warnings());
    cfg.inputs.extend(env.asked());
    cfg.inputs.extend([crate::inputs::of_files(files)]);
    let env_files = cfg.instances.iter().filter_map(crate::inputs::of_env_file);
    let env_files: Vec<_> = env_files.collect();
    env_files.into_iter().for_each(|of| cfg.inputs.extend(of));
    for w in cfg.warnings.iter_mut().chain(&mut cfg.start_warnings) {
        *w = l.shown.owned(std::mem::take(w));
    }
    Ok(cfg)
}

/// The top-level blocks by what they are.
#[derive(Debug, Default)]
struct Classified<'a> {
    defaults: Option<Block<'a>>,
    tls: Option<Block<'a>>,
    variables: Vec<Block<'a>>,
    locals: Vec<Block<'a>>,
    outputs: Vec<Block<'a>>,
    instances: Vec<Block<'a>>,
    runnables: Vec<Block<'a>>,
}

fn classify<'a>(files: &Files, blocks: Vec<Block<'a>>) -> Result<Classified<'a>> {
    let mut c = Classified::default();
    for b in blocks {
        match b.ty {
            "defaults" | "tls" => {
                let slot = if b.ty == "tls" {
                    &mut c.tls
                } else {
                    &mut c.defaults
                };
                if slot.is_some() {
                    return Err(pos_err(
                        files,
                        &b.def,
                        format!("duplicate {} block", b.ty),
                        format!("only one {} block is allowed across all config files", b.ty),
                    ));
                }
                *slot = Some(b);
            }
            "variable" => c.variables.push(b),
            "locals" => c.locals.push(b),
            "output" => c.outputs.push(b),
            "service" | "task" | crate::container::words::BLOCK => c.runnables.push(b),
            _ => c.instances.push(b),
        }
    }
    Ok(c)
}

impl<'a> Loader<'a, '_> {
    fn build(
        &mut self,
        cfg: &mut Config,
        content: crate::body::Content<'a>,
        auto: BTreeMap<String, Value>,
    ) -> Result<()> {
        let files = self.files;
        let c = classify(files, content.blocks)?;
        self.set_var("path", paths::variable(&cfg.dir));
        let inputs = vars::Inputs {
            cli: &self.opts.vars,
            auto,
            host: Some(self.opts.host),
        };
        let (vs, sensitive) = self.in_ctx(None, Probes::No, |ctx| {
            vars::resolve_variables(files, &c.variables, &inputs, ctx)
        })?;
        self.secrets = crate::secrets::Secrets::new(sensitive, &c.locals);
        let given = vs.iter().map(|(name, v)| crate::inputs::of_var(name, v));
        cfg.inputs.extend(given);
        let auto = vs
            .keys()
            .map(|name| crate::inputs::of_auto(name, inputs.auto.get(name)));
        cfg.inputs.extend(auto);
        self.set_var("var", Value::Object(vs));
        let globals = self.base.variables.clone().unwrap_or_default();
        let locals = vars::evaluate_locals(files, &c.locals, &globals, self.funcs)?;
        // Go sets `local` only when some locals block assigns something.
        if !locals.is_empty() {
            self.set_var("local", Value::Object(locals));
        }
        self.note_secret_values();
        self.root_attributes(cfg, &content.attributes)?;
        paths::resolve_home(cfg, self.opts.host).map_err(Error::msg)?;
        let (host, home) = (self.opts.host, std::path::PathBuf::from(&cfg.home));
        let unnamed = || crate::host::unnamed(host, &home);
        cfg.defaults.set_names(host.names_by_default(), unnamed);
        if let Some(b) = &c.defaults {
            self.in_ctx(None, Probes::No, |ctx| {
                defaults::decode_defaults(cfg, files, self.opts.host, b, ctx)
            })?;
        }
        if let Some(b) = &c.tls {
            self.in_ctx(None, Probes::No, |ctx| {
                defaults::decode_tls(cfg, files, self.opts.host, b, ctx)
            })?;
        }
        let mut pending = Vec::new();
        for b in &c.instances {
            pending.extend(self.expand_instance(cfg, b)?);
        }
        for b in &c.runnables {
            self.declare_runnable(cfg, b)?;
        }
        let known = declared(cfg);
        let (contested, moved) = self.apart(cfg);
        self.join_shared(cfg, &known)?;
        self.publish_runnables(cfg);
        self.evaluate(cfg, &mut pending, &known)?;
        self.decode_runnables(cfg, &known)?;
        crate::cycles::check(cfg, files, &self.decl_ranges)?;
        self.check_modules(cfg, &pending)?;
        let (outs, order) = self.in_ctx(None, Probes::No, |ctx| {
            vars::evaluate_outputs(files, &c.outputs, ctx, &self.secrets)
        })?;
        (cfg.outputs, cfg.output_order) = (outs, order);
        self.warn(cfg, &c.variables, contested, moved);
        Ok(())
    }

    /// What `doze lint` finds, and what `doze up` says besides: ports two blocks ask for (`contested`) and the blocks
    /// `moved` off theirs.
    fn warn(
        &self,
        cfg: &mut Config,
        variables: &[Block<'_>],
        contested: Vec<String>,
        moved: Vec<String>,
    ) {
        cfg.warnings = crate::lint::warnings(self.files, cfg, variables, &self.runnables);
        cfg.start_warnings = crate::container_vm::warnings(cfg);
        cfg.start_warnings.extend(crate::unset::warnings(
            cfg,
            &self.runnables,
            self.env,
            &self.decl_ranges,
        ));
        cfg.start_warnings.extend(contested);
        cfg.warnings.extend(cfg.start_warnings.iter().cloned());
        // Of this machine and not of the file, so nothing `doze lint` finds.
        cfg.start_warnings.extend(moved);
        cfg.start_warnings.extend(crate::validate::unserved(cfg));
        cfg.warnings.extend(crate::lint_paths::warnings(
            cfg,
            self.opts.host,
            &self.decl_ranges,
        ));
    }

    /// Where names are wanted: the 127.0.0.1 ports that two blocks ask for, and, where there are no names, each block at a
    /// port of its own ([`crate::spread`]) and which moved.
    fn apart(&self, cfg: &mut Config) -> (Vec<String>, Vec<String>) {
        if !cfg.defaults.wants_names() {
            return Default::default();
        }
        let of = self.runnables.iter();
        let shared = of.filter(|r| !r.enabled || r.shared.is_some());
        let off = cfg.instances.iter().filter(|i| !i.enabled);
        let skip = shared
            .map(|r| r.name.clone())
            .chain(off.map(|i| i.name.clone()))
            .collect();
        let contested = crate::clash::on_localhost(&crate::spread::wanted(cfg, &skip));
        let moved = match cfg.defaults.unnamed {
            Some(_) => crate::spread::apart(cfg, &skip, self.opts.modules, self.opts.host),
            None => Vec::new(),
        };
        (contested, moved)
    }

    /// The secret variables' and locals' own values, for the messages of this load. Of a local only a text: an object
    /// that has a password in it has ordinary words beside it.
    fn note_secret_values(&mut self) {
        for (root, name) in self.secrets.references() {
            let value = match self.base.get(root) {
                Some(Value::Object(m)) => m.get(name),
                _ => None,
            };
            if let Some(v) = value.filter(|v| root == "var" || v.as_str().is_some()) {
                self.shown.add_value(v, &format!("{root}.{name}"));
            }
        }
    }

    /// Whether each module can run the version its block names. The shape pass too: its caller may know a module's
    /// versions without the module (`lint` does).
    fn check_modules(&self, cfg: &mut Config, pending: &[Pending<'a>]) -> Result<()> {
        for p in pending {
            let Some(inst) = cfg.instances.get(p.idx) else {
                continue;
            };
            if inst.kind() != Kind::Module {
                continue;
            }
            self.opts
                .modules
                .check_support(&inst.ty, &inst.version)
                .map_err(|e| pos_err(self.files, &p.def, e, ""))?;
            let back = crate::validate::hands_back(inst, self.opts.modules);
            if let Some(i) = cfg.instances.get_mut(p.idx) {
                i.hands_back = back;
            }
        }
        Ok(())
    }

    fn root_attributes(&self, cfg: &mut Config, attrs: &BTreeMap<String, Attr<'a>>) -> Result<()> {
        for (name, attr) in attrs {
            let dst = match name.as_str() {
                "home" => &mut cfg.home,
                "data_dir" => &mut cfg.data_dir,
                "stack" => {
                    cfg.places.stack = Some(At::new(attr.file, attr.range));
                    &mut cfg.stack_name
                }
                _ => continue,
            };
            *dst = self
                .in_ctx(None, Probes::No, |ctx| decode_string(attr, ctx))
                .map_err(|ds| diag_error(self.files, ds))?;
            if name != "stack" {
                *dst = paths::against(&cfg.dir, dst);
            }
        }
        Ok(())
    }
}

pub(crate) fn declared(cfg: &Config) -> Declared {
    let mut d = Declared::default();
    for i in &cfg.instances {
        d.kind.insert(i.name.clone(), i.kind());
        if i.kind() == Kind::Module {
            d.module_types.insert(i.ty.clone());
        }
    }
    for s in &cfg.services {
        d.kind.insert(s.name.clone(), Kind::Service);
    }
    for t in &cfg.tasks {
        d.kind.insert(t.name.clone(), Kind::Task);
    }
    for c in &cfg.containers {
        d.kind.insert(c.name.clone(), Kind::Container);
    }
    d
}
