//! A config as its files alone make it: without what `--var`, `DOZE_VAR_<name>` and the shell's environment gave. Another
//! shell gives other values, and then blocks differ that nobody edited. Two readings of the files alone differ only by an
//! edit: to doze.hcl, to a `*.auto.doze.vars` or to `.env`.

use crate::host::{Host, PortsHere};
use crate::inputs::Inputs;
use crate::load::{Options, load_shape};
use crate::model::{Config, Transport, Unnamed};
use crate::vars::ENV_PREFIX;
use doze_order::Keyed as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the prints are of, among a config's other [`Inputs`].
const PLAIN: &str = "plain ";

/// A host whose environment says where doze and the person's folder are, and nothing else.
struct Plain<'a>(&'a dyn Host);

/// Where doze is, and which of its names lead here: not a value that a person gives a stack.
fn is_kept(name: &str) -> bool {
    ["HOME", "DOZE_HOME", "DOZE_ZONE"].contains(&name)
}

impl Host for Plain<'_> {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        let all = self.0.env_lookup();
        Arc::new(move |name| all(name).filter(|_| is_kept(name)))
    }
    fn cwd(&self) -> PathBuf {
        self.0.cwd()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        self.0.home_dir()
    }
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        self.0.valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        self.0.route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String> {
        self.0.check_certificate(cert, key, domain)
    }
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed> {
        self.0.unnamed(home, zone)
    }
    fn ports_here(&self, data_dir: &Path) -> PortsHere {
        self.0.ports_here(data_dir)
    }
    fn someone_has(&self, port: u16, protocol: Transport) -> bool {
        self.0.someone_has(port, protocol)
    }
    fn names_by_default(&self) -> bool {
        self.0.names_by_default()
    }
}

/// Whether `cfg` was read with a value that `opts` has and the files have not.
fn is_given(cfg: &Config, opts: &Options<'_>) -> bool {
    let from_outside = |of: &String| match crate::inputs::variable(of) {
        Some((true, name)) => !is_kept(name) && opts.host.env(name).is_some(),
        Some((false, name)) => opts.host.env(&format!("{ENV_PREFIX}{name}")).is_some(),
        None => false,
    };
    !opts.vars.is_empty() || cfg.inputs.keys().any(from_outside)
}

/// The prints of what the files of `cfg`, the shape at `path` read with `opts`, make by themselves; `None`: they make nothing
/// without a value from outside. They are read again only when one was given.
#[must_use]
pub fn prints(path: &str, opts: &Options<'_>, cfg: &Config) -> Option<Inputs> {
    if !is_given(cfg, opts) {
        return Some(of(cfg));
    }
    let alone = Options {
        host: &Plain(opts.host),
        modules: opts.modules,
        vars: BTreeMap::new(),
        version: opts.version.clone(),
        shares: opts.shares,
    };
    load_shape(path, &alone).ok().map(|cfg| of(&cfg))
}

/// `cfg` with those among its inputs, as a daemon writes them down.
#[must_use]
pub fn noted(path: &str, opts: &Options<'_>, mut cfg: Config) -> Config {
    if let Some(prints) = prints(path, opts, &cfg) {
        cfg.inputs.extend(prints);
    }
    cfg
}

fn of(cfg: &Config) -> Inputs {
    let mut out = Inputs::new();
    let variables = cfg.inputs.iter();
    let variables = variables.filter(|(of, _)| crate::inputs::variable(of).is_some());
    out.extend(variables.map(|(of, print)| (format!("{PLAIN}{of}"), print.clone())));
    for (name, print) in cfg.block_fingerprints() {
        if !print.url.is_empty() {
            out.insert(format!("{PLAIN}{URL}{name}"), print.url);
        }
        out.insert(format!("{PLAIN}{BLOCK}{name}"), print.fingerprint);
    }
    let settings = cfg.setting_prints().into_iter();
    out.extend(settings.map(|(name, print)| (format!("{PLAIN}{SETTING}{name}"), print)));
    out
}

const BLOCK: &str = "block ";
const URL: &str = "url ";
const SETTING: &str = "setting ";

/// What an edit changed, whatever values were given beside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits(Vec<String>);

impl Edits {
    /// Between what a daemon noted and the files `now`; `None`: it noted nothing of the kind.
    #[must_use]
    pub fn between(then: &Inputs, now: &Inputs) -> Option<Edits> {
        let then: Inputs = then
            .iter()
            .filter(|(of, _)| of.starts_with(PLAIN))
            .map(|(of, print)| (of.clone(), print.clone()))
            .keyed();
        (!then.is_empty()).then(|| Edits(crate::fingerprint::differing(&then, now)))
    }

    fn has(&self, kind: &str, name: &str) -> bool {
        let of = format!("{PLAIN}{kind}{name}");
        self.0.contains(&of)
    }

    #[must_use]
    pub fn block(&self, name: &str) -> bool {
        self.has(BLOCK, name)
    }

    #[must_use]
    pub fn url(&self, name: &str) -> bool {
        self.has(URL, name)
    }

    #[must_use]
    pub fn setting(&self, name: &str) -> bool {
        self.has(SETTING, name)
    }

    /// The variable `name` of `env()`: `.env` has another value for it.
    #[must_use]
    pub fn dotenv(&self, name: &str) -> bool {
        self.has("env ", name)
    }

    /// The variable `name`, of a `variable` block or of `env()`.
    #[must_use]
    pub fn variable(&self, name: &str) -> bool {
        let variables = self.0.iter().filter_map(|of| of.strip_prefix(PLAIN));
        let mut names = variables.filter_map(crate::inputs::variable);
        names.any(|(_, n)| n == name)
    }
}
