#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::model::{Command, Container};

fn app(port: u16, f: impl FnOnce(&mut Command)) -> Instance {
    let mut c = Command::default();
    f(&mut c);
    Instance {
        port,
        spec: Spec::Command(Box::new(c)),
        ..Instance::default()
    }
}

fn container(port: u16, host_port: bool) -> Instance {
    Instance {
        port,
        spec: Spec::Container(Box::new(Container {
            port,
            host_port,
            ..Container::default()
        })),
        ..Instance::default()
    }
}

fn module(port: u16) -> Instance {
    Instance {
        port,
        spec: Spec::Module(crate::model::ModuleBody::default()),
        ..Instance::default()
    }
}

/// (case, block, names on, what it fixes, whether doze holds 127.0.0.1 at its own port with names on)
type Case = (
    &'static str,
    Instance,
    bool,
    &'static [(u16, &'static str)],
    bool,
);

/// Apps, services and tasks.
fn commands() -> Vec<Case> {
    let mailpit = app(2525, |c| c.console = "http://127.0.0.1:8025".into());
    let listened = Instance {
        listen: "127.0.0.1:9000".into(),
        ..app(3000, |_| {})
    };
    let task = app(4000, |c| c.task = true);
    vec![
        (
            "an app's port",
            app(3000, |_| {}),
            true,
            &[(3000, "port = 3000")],
            true,
        ),
        (
            "an app's port, names off",
            app(3000, |_| {}),
            false,
            &[(3000, "port = 3000")],
            true,
        ),
        (
            "market's mailpit: its port and its console",
            mailpit,
            true,
            &[
                (2525, "port = 2525"),
                (8025, "console = \"http://127.0.0.1:8025\""),
            ],
            true,
        ),
        ("a task fixes nothing", task, true, &[], false),
        ("no port", app(0, |_| {}), true, &[], false),
        (
            "a listen elsewhere is the port's",
            Instance {
                listen: "10.0.0.5:3000".into(),
                ..app(3000, |_| {})
            },
            true,
            &[(3000, "port = 3000")],
            true,
        ),
        (
            "a loopback listen",
            listened,
            true,
            &[(9000, "listen = \"127.0.0.1:9000\"")],
            false,
        ),
    ]
}

/// Containers and modules, names on and off.
fn others() -> Vec<Case> {
    vec![
        (
            "post's mail: a container reached by its name",
            container(8025, false),
            true,
            &[],
            false,
        ),
        (
            "a container asking for host_port",
            container(8025, true),
            true,
            &[(8025, "host_port = 8025")],
            true,
        ),
        (
            "a container, names off",
            container(8080, false),
            false,
            &[(8080, "port = 8080 (names off)")],
            false,
        ),
        ("a module, names on", module(5432), true, &[], false),
        (
            "a module, names off",
            module(5432),
            false,
            &[(5432, "port = 5432 (names off)")],
            false,
        ),
    ]
}

/// What each block fixes, and whether doze holds 127.0.0.1 at its own port.
#[test]
fn what_each_block_fixes() {
    for (case, i, names, want, holds) in commands().into_iter().chain(others()) {
        let got: Vec<(u16, String)> = fixed(&i, names)
            .into_iter()
            .map(|f| (f.port, f.why))
            .collect();
        let want: Vec<(u16, String)> = want.iter().map(|(p, w)| (*p, (*w).to_owned())).collect();
        assert_eq!(got, want, "{case}");
        if names {
            assert_eq!(holds_own_port(&i), holds, "{case}: holds its own port");
        }
        assert_eq!(
            fixed(&i, names),
            fixed(&i, names),
            "{case}: asked twice, the same answer"
        );
    }
}

#[test]
fn loopback_ports() {
    for (addr, want) in [
        ("http://127.0.0.1:8025", Some(8025)),
        ("http://localhost:3000/admin", Some(3000)),
        ("[::1]:5432", Some(5432)),
        ("127.0.0.1:0", None),
        ("http://mail.post.doze:8025", None),
        ("", None),
        ("unix:/tmp/s.sock", None),
    ] {
        assert_eq!(loopback_port(addr), want, "{addr}");
    }
}
