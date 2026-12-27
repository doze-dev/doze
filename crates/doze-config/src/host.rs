//! What a load reads from the machine it runs on: the environment, the working folder, the home
//! folder, and the domain and certificate checks (which belong to doze-names). Tests give the
//! oracle's machine; the CLI gives [`OsHost`].

use crate::model::{Transport, Unnamed};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The ports of this machine, for a stack whose blocks are given other ones than their own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortsHere {
    /// Those its daemon gave ([`crate::Config::moved_ports`]), or the last one that ran.
    pub given: BTreeMap<String, u16>,
    /// That daemon runs, and listens at them itself.
    pub runs: bool,
    /// Whether [`Host::someone_has`] is asked for the others.
    pub look: bool,
}

pub trait Host {
    /// The environment (`DOZE_HOME`, `DOZE_ZONE`, `DOZE_VAR_<name>`, and `env(…)` in expressions, which reads
    /// the project's `.env` after it: [`crate::dotenv`]).
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup;
    /// One environment variable.
    fn env(&self, name: &str) -> Option<String> {
        (self.env_lookup())(name)
    }
    /// The folder relative paths are read against (Go's process working directory).
    fn cwd(&self) -> PathBuf;
    /// The user's home folder (Go's `os.UserHomeDir`).
    fn home_dir(&self) -> Option<PathBuf>;
    /// The machine's doze home: `$DOZE_HOME`, else the platform's place. A stack's own `home` does not move it.
    fn doze_home(&self) -> Option<PathBuf> {
        match self.env("DOZE_HOME").filter(|h| !h.is_empty()) {
            Some(home) => Some(PathBuf::from(home)),
            None => self.home_dir().map(|home| home.join(".doze")),
        }
    }
    /// doze-names' `ValidDomain`: the reason `host` is not a domain name an app may declare.
    fn valid_domain(&self, host: &str) -> Result<(), String>;
    /// doze-names' `RouteDomain`: the name a wildcard (`*.x`) is routed under.
    fn route_domain(&self, host: &str) -> String;
    /// doze-names' `CheckCertificate`: the reason the pair does not serve `domain`.
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String>;

    /// Why this machine does not lead the `.doze` names of `home` to it, given what `DOZE_ZONE` says; `None` where it
    /// does. doze-names' `here` decides, for a stack as for every list.
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed>;
    /// The ports here, for the stack whose state is in `data_dir`.
    fn ports_here(&self, _data_dir: &Path) -> PortsHere {
        PortsHere::default()
    }
    /// Whether some program listens at `port` of 127.0.0.1.
    fn someone_has(&self, _port: u16, _protocol: Transport) -> bool {
        false
    }
    /// Whether a stack that says nothing of `names` has them. Only Go's oracle says no: it is held to a doze that had
    /// them off.
    fn names_by_default(&self) -> bool {
        true
    }

    /// `path` made absolute against [`Host::cwd`] (Go's `filepath.Abs`), lexically cleaned.
    fn abs(&self, path: &Path) -> PathBuf {
        crate::paths::clean(&if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd().join(path)
        })
    }
}

/// Why a stack that would have names has none on this machine; `None` where it has them. Nobody is asked anything.
pub(crate) fn unnamed(host: &dyn Host, home: &Path) -> Option<Unnamed> {
    host.unnamed(home, host.env("DOZE_ZONE").as_deref())
}

/// The process's own environment, working folder and home, with doze-names' checks given by the
/// caller (doze-config does not link doze-names).
pub struct OsHost<'a> {
    pub domains: &'a dyn DomainChecks,
}

/// The doze-names half of [`Host`].
pub trait DomainChecks {
    fn valid_domain(&self, host: &str) -> Result<(), String>;
    fn route_domain(&self, host: &str) -> String;
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String>;
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed>;
}

impl std::fmt::Debug for OsHost<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OsHost")
    }
}

impl Host for OsHost<'_> {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        std::sync::Arc::new(|name: &str| {
            if name.is_empty() || name.contains(['=', '\0']) {
                return None;
            }
            std::env::var(name).ok()
        })
    }
    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
    }
    fn home_dir(&self) -> Option<PathBuf> {
        std::env::home_dir()
    }
    fn doze_home(&self) -> Option<PathBuf> {
        doze_projects::home().ok()
    }
    fn valid_domain(&self, host: &str) -> Result<(), String> {
        self.domains.valid_domain(host)
    }
    fn route_domain(&self, host: &str) -> String {
        self.domains.route_domain(host)
    }
    fn check_certificate(&self, cert: &Path, key: &Path, domain: &str) -> Result<(), String> {
        self.domains.check_certificate(cert, key, domain)
    }
    fn unnamed(&self, home: &Path, zone: Option<&str>) -> Option<Unnamed> {
        self.domains.unnamed(home, zone)
    }
}
