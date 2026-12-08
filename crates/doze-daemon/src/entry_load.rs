//! Reading doze.hcl: the stack, or one block alone, through doze-config with this process's machine and doze-names'
//! domain checks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The stack at `path`, as the CLI loads it: this process's environment (`DOZE_VAR_*` included), doze-names' checks.
pub(super) fn load(
    path: &str,
    version: &str,
    modules: &dyn doze_config::modules::Modules,
    env: BTreeMap<String, String>,
) -> Result<doze_config::Config, String> {
    let cfg = with_options(version, modules, env, |opts| doze_config::load(path, opts))?;
    not_run_yet(&cfg)?;
    Ok(cfg)
}

/// A `container` block loads, but this daemon does not drive the containers engine yet (track S1, its second pull
/// request): refused by name rather than handed to the module pool as if it were a module.
fn not_run_yet(cfg: &doze_config::Config) -> Result<(), String> {
    match cfg
        .instances
        .iter()
        .find(|i| i.enabled && i.kind() == doze_config::Kind::Container)
    {
        Some(i) => Err(format!(
            "{}: this doze reads container blocks but does not run them yet; set enabled = false on it for now",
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
        #[allow(clippy::print_stderr)]
        {
            eprintln!("doze daemon: {}", found.line());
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
    not_run_yet(&cfg)?;
    Ok(cfg)
}

pub(crate) fn with_options(
    version: &str,
    modules: &dyn doze_config::modules::Modules,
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
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        self.os.valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        self.os.route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String> {
        self.os.check_certificate(cert, key, domain)
    }
}

/// doze-names' domain checks for the config.
struct Domains;

impl doze_config::host::DomainChecks for Domains {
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
    fn a_container_block_is_refused_by_name_until_the_daemon_drives_the_engine() {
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
            e.contains(
                "container \"search\": this doze reads container blocks but does not run them yet"
            ),
            "{e}"
        );
        let off = "container \"search\" {\n  image = \"m:1\"\n  enabled = false\n}\n";
        assert!(super::parse_block(off, &path, "0.0.0", &doze_config::NoModules, env).is_ok());
    }
}
