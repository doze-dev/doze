//! Where the engine is, for everything that talks to it: the commands, a stack's daemon, the one of the shared containers
//! and the app. One rule:
//!
//! | First that holds                                         | The run directory                | The control protocol is spoken on |
//! |----------------------------------------------------------|----------------------------------|-----------------------------------|
//! | `DOZE_CONTAINERS_RUN` names one                          | that                             | `engine.sock`                     |
//! | Linux, where the engine is a root service of the system  | [`SYSTEM_RUN`]                   | `docker.sock`, its one socket     |
//! | macOS, and any test ([`Asked::test`])                    | under the doze home ([`Dirs`])   | `engine.sock`                     |
//!
//! `DOZE_CONTAINERS_DATA` names the data directory in the same way.

use crate::dirs::{self, Dirs, SYSTEM_DATA, SYSTEM_RUN};
use std::path::{Path, PathBuf};

/// The variable that names the run directory of an engine started elsewhere.
pub const RUN_VAR: &str = "DOZE_CONTAINERS_RUN";
/// The one that names its data directory.
pub const DATA_VAR: &str = "DOZE_CONTAINERS_DATA";

/// What it goes by.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// The doze home.
    pub home: &'a Path,
    /// The person's temporary directory.
    pub tmp: &'a Path,
    /// This is a test, whose home is a throwaway one: it never gets the system's engine, which is the person's own.
    pub test: bool,
}

/// The engine's directories on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub run: PathBuf,
    pub data: PathBuf,
    /// The daemon's own log. A Linux root service logs to journald instead.
    pub log: PathBuf,
    /// The run directory is the system's (a Linux root service).
    pub system: bool,
}

impl Place {
    /// `var` reads the environment; a variable set to nothing is as good as none.
    #[must_use]
    pub fn of(asked: &Asked<'_>, var: impl Fn(&str) -> Option<String>) -> Place {
        Place::on(cfg!(target_os = "linux"), asked, var)
    }

    /// The same, by this process's own environment. `test` is as [`Asked::test`].
    #[must_use]
    pub fn here(home: &Path, test: bool) -> Place {
        let tmp = std::env::temp_dir();
        let asked = Asked {
            home,
            tmp: &tmp,
            test,
        };
        Place::of(&asked, |name| std::env::var(name).ok())
    }

    fn on(linux: bool, asked: &Asked<'_>, var: impl Fn(&str) -> Option<String>) -> Place {
        let named = |name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = Dirs::under(asked.home, asked.tmp);
        let (run, data) = match linux && !asked.test {
            true => (PathBuf::from(SYSTEM_RUN), PathBuf::from(SYSTEM_DATA)),
            false => (home.run, home.data),
        };
        let run_var = named(RUN_VAR);
        Place {
            system: linux && !asked.test && run_var.is_none(),
            run: run_var.unwrap_or(run),
            data: named(DATA_VAR).unwrap_or(data),
            log: home.log,
        }
    }

    /// The socket the control protocol is spoken on. Every socket the daemon listens on speaks both protocols; a Linux
    /// root service has one, the Docker socket (systemd holds only that one, 0660 for the group), so it is used there.
    /// Elsewhere the daemon's own control socket.
    #[must_use]
    pub fn socket(&self) -> PathBuf {
        if self.system {
            self.docker_socket()
        } else {
            self.run.join(dirs::CONTROL_SOCKET)
        }
    }

    /// The Docker Engine API's socket.
    #[must_use]
    pub fn docker_socket(&self) -> PathBuf {
        self.run.join(dirs::DOCKER_SOCKET)
    }

    /// `unix:///…/docker.sock`: what DOCKER_HOST is set to.
    #[must_use]
    pub fn docker_host(&self) -> String {
        format!("unix://{}", self.docker_socket().display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn socket(linux: bool, test: bool, vars: &[(&str, &str)]) -> (String, bool) {
        let asked = Asked {
            home: Path::new("/h/.doze"),
            tmp: Path::new("/t"),
            test,
        };
        let var = |n: &str| {
            let set = vars.iter().find(|(name, _)| *name == n);
            set.map(|(_, v)| (*v).to_owned())
        };
        let place = Place::on(linux, &asked, var);
        (place.socket().display().to_string(), place.system)
    }

    #[test]
    fn every_case_of_the_rule() {
        let system = ("/run/doze-containers/docker.sock".to_owned(), true);
        let home = ("/h/.doze/containers/run/engine.sock".to_owned(), false);
        let named = ("/e/engine.sock".to_owned(), false);
        assert_eq!(socket(true, false, &[]), system);
        assert_eq!(socket(true, false, &[(RUN_VAR, "")]), system);
        assert_eq!(socket(true, true, &[]), home);
        assert_eq!(socket(false, false, &[]), home);
        assert_eq!(socket(false, true, &[]), home);
        for (linux, test) in [(true, false), (true, true), (false, false), (false, true)] {
            assert_eq!(socket(linux, test, &[(RUN_VAR, "/e")]), named);
        }
    }

    #[test]
    fn the_data_is_the_systems_or_the_homes_or_as_named() {
        let data = |linux, test, set: Option<&str>| {
            let asked = Asked {
                home: Path::new("/h"),
                tmp: Path::new("/t"),
                test,
            };
            let place = Place::on(linux, &asked, |n| {
                set.filter(|_| n == DATA_VAR).map(str::to_owned)
            });
            place.data.display().to_string()
        };
        assert_eq!(data(true, false, None), SYSTEM_DATA);
        assert_eq!(data(true, true, None), "/h/containers/data");
        assert_eq!(data(false, false, None), "/h/containers/data");
        assert_eq!(data(true, false, Some("/d")), "/d");
    }
}
