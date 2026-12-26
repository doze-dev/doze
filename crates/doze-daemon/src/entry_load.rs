//! Reading doze.hcl: the stack, or one block alone, through doze-config with this process's machine and doze-names'
//! domain checks.

use doze_config::model::Unnamed;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The stack at `path`, as the CLI loads it: this process's environment (`DOZE_VAR_*` included), doze-names' checks. `joins`
/// says where its shared containers are.
pub(crate) fn load(
    path: &str,
    version: &str,
    modules: &dyn doze_config::modules::Modules,
    env: BTreeMap<String, String>,
    joins: &dyn doze_config::Shares,
) -> Result<doze_config::Config, String> {
    with_shares(version, modules, joins, env, |opts| read(path, opts, false))
}

/// What the daemon of the shared containers starts with. They are not in it: its record has them.
const HOST: &str = "stack = \"shared\"\n";

/// Whether the daemon of the shared containers of `home` has names on. It is every project's, so the one that starts it
/// does not decide: neither its doze.hcl nor its environment is asked. A project with names off is told an address on
/// 127.0.0.1 all the same (`ShareAsk::no_names`). Off is for tests and proofs ([`doze_projects::shared::names_off`]).
pub(crate) fn host_has_names(home: &Path) -> bool {
    !doze_projects::shared::names_off(home).exists()
}

/// Whether `config` is what this process's doze home starts the daemon of the shared containers with.
pub(super) fn is_host(config: &Path) -> bool {
    doze_os::home::doze_home().is_ok_and(|h| doze_projects::shared::is_config(&h, config))
}

/// The config at `path`: the file, or what stands for one at the path that is doze's own daemon's. A file there is not
/// read.
pub(super) fn read(
    path: &str,
    opts: &doze_config::Options<'_>,
    shape: bool,
) -> Result<doze_config::Config, doze_config::Error> {
    let home = opts.host.doze_home();
    if let Some(home) = home.filter(|h| doze_projects::shared::is_config(h, Path::new(path))) {
        let mut cfg = doze_config::parse(HOST, path, opts, shape)?;
        cfg.defaults.names = host_has_names(&home);
        cfg.defaults.unnamed = None;
        return Ok(cfg);
    }
    let cfg = match shape {
        true => doze_config::load_shape(path, opts),
        false => doze_config::load(path, opts),
    }?;
    // Only the daemon of the shared containers has a config whose place is its home's: no project makes itself it.
    if crate::share::is_host(&cfg) {
        return Err(doze_config::Error::msg(
            "a project in a folder called \"shared\" cannot have the folder above as its `home`: name another",
        ));
    }
    Ok(cfg)
}

/// Why a block of this kind is not added to a running stack, for the kinds that are not. A container's engine work (a
/// pull, the container made) is done at `up`.
fn only_at_up(kind: doze_config::Kind) -> Option<&'static str> {
    match kind {
        doze_config::Kind::Container => Some("a container"),
        doze_config::Kind::Module
        | doze_config::Kind::App
        | doze_config::Kind::Service
        | doze_config::Kind::Task => None,
    }
}

/// Refuses a block that is not added to a running stack by name, rather than hand it to the module pool as if it were
/// a module.
fn not_live_yet(cfg: &doze_config::Config) -> Result<(), String> {
    let refused = cfg
        .instances
        .iter()
        .filter(|i| i.enabled)
        .find_map(|i| only_at_up(i.kind()).map(|what| (i, what)));
    match refused {
        Some((i, what)) => Err(format!(
            "{}: {what} is not added to a running stack yet; write it into doze.hcl and run `doze up`",
            i.title()
        )),
        None => Ok(()),
    }
}

/// The daemon's half of #186: a stack whose state folder is the default place (`<home>/projects/<slug>`, no
/// `data_dir`) and does not exist yet takes over the folder an older doze named another way, when that folder's
/// record names this project and nothing runs from it. Called before the run folder is made (`no_daemon_yet`), so
/// the new folder is still missing. The CLI's `up` has usually done it already; what was found is one line in the
/// daemon's log.
pub(super) fn adopt_legacy(cfg: &doze_config::Config) {
    let (home, path) = (Path::new(&cfg.home), Path::new(&cfg.path));
    if Path::new(&cfg.data_dir) != doze_projects::StackKey::for_config(home, path).dir() {
        return;
    }
    // Only when the new folder does not exist at all: an `up` starting this daemon holds files in its `run/`.
    let opts = doze_projects::legacy::Opts {
        only_if_absent: true,
        ..Default::default()
    };
    if let (Some(found), _) = doze_projects::legacy::adopt_with(home, path, opts) {
        {
            crate::say::say(format_args!("{}", found.line()));
        }
    }
}

/// One block read alone as if it were in the stack at `path` (Go's `Parse` of the add op's block): its references to
/// other instances do not resolve.
pub(crate) fn parse_block(
    block: &str,
    path: &str,
    version: &str,
    modules: &dyn doze_config::modules::Modules,
    env: BTreeMap<String, String>,
) -> Result<doze_config::Config, String> {
    let cfg = with_options(version, modules, env, |opts| {
        doze_config::parse(block, path, opts, false)
    })?;
    not_live_yet(&cfg)?;
    Ok(cfg)
}

/// `f` with this process's machine, for a read that starts nothing: nobody is asked about a shared container.
pub(crate) fn with_options(
    version: &str,
    modules: &dyn doze_config::modules::Modules,
    env: BTreeMap<String, String>,
    f: impl FnOnce(&doze_config::Options<'_>) -> Result<doze_config::Config, doze_config::Error>,
) -> Result<doze_config::Config, String> {
    with_shares(version, modules, &doze_config::NoShares, env, f)
}

fn with_shares(
    version: &str,
    modules: &dyn doze_config::modules::Modules,
    shares: &dyn doze_config::Shares,
    env: BTreeMap<String, String>,
    f: impl FnOnce(&doze_config::Options<'_>) -> Result<doze_config::Config, doze_config::Error>,
) -> Result<doze_config::Config, String> {
    let domains = Domains;
    let host = Overlay {
        os: doze_config::host::OsHost { domains: &domains },
        env: Arc::new(env),
    };
    let opts = doze_config::Options {
        host: &host,
        modules,
        vars: BTreeMap::new(),
        version: version.into(),
        shares,
    };
    f(&opts).map_err(|e| e.to_string())
}

/// This process's machine, with some variables set first.
struct Overlay<'a> {
    os: doze_config::host::OsHost<'a>,
    env: Arc<BTreeMap<String, String>>,
}

impl doze_config::host::Host for Overlay<'_> {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        let (os, env) = (self.os.env_lookup(), self.env.clone());
        Arc::new(move |name: &str| env.get(name).cloned().or_else(|| os(name)))
    }
    fn cwd(&self) -> PathBuf {
        self.os.cwd()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        self.os.home_dir()
    }
    fn doze_home(&self) -> Option<PathBuf> {
        match self.env.get("DOZE_HOME").filter(|h| !h.is_empty()) {
            Some(home) => Some(PathBuf::from(home)),
            None => self.os.doze_home(),
        }
    }
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        self.os.valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        self.os.route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String> {
        self.os.check_certificate(cert, key, domain)
    }
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed> {
        self.os.unnamed(home, zone)
    }
    fn ports_here(&self, data_dir: &Path) -> doze_config::host::PortsHere {
        crate::moved_ports::here(data_dir)
    }
    fn someone_has(&self, port: u16, protocol: doze_config::model::Transport) -> bool {
        crate::moved_ports::someone_has(port, protocol)
    }
}

/// Why a stack of `home` has no `.doze` names here, in the config's words: doze-names' one answer.
pub fn unnamed(home: &Path, zone: Option<&str>) -> Option<Unnamed> {
    use doze_names::here::{Lead, Switch};
    match Lead::of(home, Switch::of(zone)) {
        Lead::Here => None,
        Lead::SwitchedOff => Some(Unnamed::SwitchedOff),
        Lead::NotSetUp => Some(Unnamed::NotSetUp),
    }
}

/// doze-names' domain checks for the config.
struct Domains;

impl doze_config::host::DomainChecks for Domains {
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed> {
        unnamed(home, zone)
    }
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        doze_names::domains::valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        doze_names::domains::route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, _domain: &str) -> Result<(), String> {
        for f in [cert, key] {
            if !f.exists() {
                return Err(format!("{} does not exist", f.display()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn a_container_block_is_not_added_to_a_running_stack() {
        let dir =
            std::env::temp_dir().join(format!("doze-daemon-container-{}", std::process::id()));
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        let env = std::collections::BTreeMap::from([(
            "DOZE_HOME".to_owned(),
            dir.join("home").to_string_lossy().into_owned(),
        )]);
        let block = "container \"search\" {\n  image = \"m:1\"\n  port = 7700\n}\n";
        let e = super::parse_block(block, &path, "0.0.0", &doze_config::NoModules, env.clone())
            .unwrap_err();
        assert!(
            e.contains("container \"search\": a container is not added to a running stack yet"),
            "{e}"
        );
        let off = "container \"search\" {\n  image = \"m:1\"\n  enabled = false\n}\n";
        assert!(super::parse_block(off, &path, "0.0.0", &doze_config::NoModules, env).is_ok());
    }

    /// Whichever project starts it, and with whatever in its shell.
    #[test]
    fn only_a_file_in_the_home_turns_the_names_of_shared_containers_off() {
        let home = std::env::temp_dir().join(format!("doze-daemon-host-{}", std::process::id()));
        let path = doze_projects::shared::config(&home);
        let off = doze_projects::shared::names_off(&home);
        for (zone, on) in [("on", true), ("off", true), ("on", false), ("off", false)] {
            if !on {
                std::fs::create_dir_all(off.parent().unwrap()).unwrap();
                std::fs::write(&off, "").unwrap();
            }
            let env = [
                ("DOZE_HOME", home.to_string_lossy().into_owned()),
                ("DOZE_ZONE", zone.to_owned()),
            ];
            let env = env.map(|(k, v)| (k.to_owned(), v)).into();
            let cfg = super::with_options("0.0.0", &doze_config::NoModules, env, |o| {
                super::read(&path.to_string_lossy(), o, false)
            });
            assert_eq!(cfg.unwrap().defaults.names, on, "{zone}");
            assert_eq!(super::host_has_names(&home), on);
            assert_eq!(home.exists(), !on, "{zone}: nothing is made");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A stack with a shared container is read without asking anybody, and one is not added to a running stack.
    #[test]
    fn a_shared_container_is_not_added_to_a_running_stack() {
        let dir = std::env::temp_dir().join(format!("doze-daemon-shared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        let block = "container \"db\" {\n  image = \"postgres:18\"\n  shared = true\n}\n";
        std::fs::write(&path, block).unwrap();
        let env = std::collections::BTreeMap::from([(
            "DOZE_HOME".to_owned(),
            dir.join("home").to_string_lossy().into_owned(),
        )]);
        let none = &doze_config::NoModules;
        super::with_options("0.0.0", none, env.clone(), |o| doze_config::load(&path, o)).unwrap();
        let e = super::parse_block(block, &path, "0.0.0", none, env).unwrap_err();
        assert!(
            e.contains("container \"db\": a container is not added to a running stack yet"),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
