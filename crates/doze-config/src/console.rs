//! `console` on a `service`: the web page it serves on this machine beside its `port` (a mail catcher's inbox, whose
//! port speaks SMTP), as doze can bring a client to it. The one reading of the argument for where the service's plain
//! name leads and what Open opens.

use crate::model::{Instance, Kind, Spec};

/// A service's web page at a loopback address of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Console {
    /// As the block writes it.
    pub url: String,
    /// Where the program serves it: `127.0.0.1:8025`.
    pub at: String,
    pub port: u16,
    /// It speaks TLS there (`https://127.0.0.1:8443`).
    pub tls: bool,
    /// What follows the address: `/inbox?new`; empty for the page at its root.
    pub path: String,
}

/// The page `i` says it serves on this machine. `None` for a block that is not a service (an app's name is the app), for
/// one without a `console`, for a console on any other host (doze never goes there for somebody), and for one on 80 or
/// 443, where the front door itself listens.
#[must_use]
pub fn of(i: &Instance) -> Option<Console> {
    let Spec::Command(c) = &i.spec else {
        return None;
    };
    if i.kind() != Kind::Service {
        return None;
    }
    let port = crate::ports::loopback_port(&c.console).filter(|p| !matches!(p, 80 | 443))?;
    at(&c.console, port)
}

/// The page at `url`, which has `port`.
#[must_use]
pub fn at(url: &str, port: u16) -> Option<Console> {
    let (scheme, rest) = url.split_once("://")?;
    let (at, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    Some(Console {
        url: url.to_owned(),
        at: at.to_owned(),
        port,
        tls: scheme == "https",
        path: match path {
            "/" => String::new(),
            p if p.is_empty() || p.starts_with('/') => p.to_owned(),
            p => format!("/{p}"),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Command;

    fn block(kind: Kind, console: &str) -> Instance {
        Instance {
            kind: Some(kind),
            port: 2525,
            spec: Spec::Command(Box::new(Command {
                console: console.into(),
                ..Command::default()
            })),
            ..Instance::default()
        }
    }

    #[test]
    fn a_services_loopback_console_is_read_whole() {
        let rows = [
            ("http://127.0.0.1:8025", "127.0.0.1:8025", 8025, false, ""),
            ("http://127.0.0.1:8025/", "127.0.0.1:8025", 8025, false, ""),
            (
                "http://localhost:9001/ui?a=/b",
                "localhost:9001",
                9001,
                false,
                "/ui?a=/b",
            ),
            (
                "https://[::1]:8443?tab=1",
                "[::1]:8443",
                8443,
                true,
                "/?tab=1",
            ),
        ];
        for (url, at, port, tls, path) in rows {
            let want = Console {
                url: url.into(),
                at: at.into(),
                port,
                tls,
                path: path.into(),
            };
            assert_eq!(of(&block(Kind::Service, url)), Some(want), "{url}");
        }
    }

    #[test]
    fn any_other_host_the_front_doors_ports_and_other_blocks_have_none() {
        for url in [
            "",
            "http://console.example.com:8025",
            "http://192.168.1.9:8025",
            "http://127.0.0.1:8025@evil.example:80",
            "http://127.0.0.1.example.com:8025",
            "http://user@127.0.0.1:8025",
            "http://127.0.0.1",
            "http://127.0.0.1:80",
            "https://localhost:443/x",
        ] {
            assert_eq!(of(&block(Kind::Service, url)), None, "{url}");
        }
        assert_eq!(of(&block(Kind::App, "http://127.0.0.1:8025")), None);
    }
}
