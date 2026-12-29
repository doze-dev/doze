#![allow(clippy::unwrap_used)]

use super::{SharedSettings, name_of, valid_name};
use crate::model::{Container, Instance, Kind, Mount, Probe, Sleep, Spec, Transport, Volume};
use std::time::Duration;

/// A Postgres as a block has it.
fn postgres() -> Instance {
    let c = Container {
        image: "postgres:18".into(),
        port: 5432,
        env: [("POSTGRES_PASSWORD".to_owned(), "hunter2x".to_owned())].into(),
        volumes: vec![volume("data", "/var/lib/postgresql")],
        trust_doze_ca: true,
        init: true,
        ..Container::default()
    };
    Instance {
        kind: Some(Kind::Container),
        name: "db".into(),
        port: 5432,
        spec: Spec::Container(Box::new(c)),
        ..Instance::default()
    }
}

fn volume(name: &str, path: &str) -> Volume {
    Volume {
        name: name.into(),
        path: path.into(),
        read_only: false,
    }
}

fn mount(source: &str, path: &str) -> Mount {
    Mount {
        source: source.into(),
        path: path.into(),
        read_only: false,
        create: false,
    }
}

fn probe(kind: &str) -> Option<Probe> {
    Some(Probe {
        kind: kind.into(),
        arg: String::new(),
    })
}

type Edit = fn(&mut Instance, &mut Container);

/// The settings of [`postgres`] after `edit`.
fn with(edit: impl FnOnce(&mut Instance, &mut Container)) -> SharedSettings {
    let mut i = postgres();
    let mut c = i.container().unwrap().clone();
    edit(&mut i, &mut c);
    i.spec = Spec::Container(Box::new(c));
    SharedSettings::of(&i).unwrap()
}

fn plain() -> SharedSettings {
    with(|_, _| ())
}

/// A line of an env file that is no variable may be a secret.
#[test]
fn a_name_that_may_be_a_secret_is_not_said() {
    let bare = "postgres://admin:hunter2@db/app?sslmode";
    let other = with(|_, c| {
        c.env.insert(bare.into(), "require".into());
        c.env.insert("hUnter2Zz".into(), "=".into());
        c.env.insert("MORE".into(), "1".into());
    });
    let said = plain().differs(&other);
    assert_eq!(said, ["MORE", "a line that is not NAME=value"]);
    assert!(!format!("{other:?}").to_lowercase().contains("hunter"));
    let broken = with(|_, c| drop(c.env.insert("hunter\0".into(), String::new())));
    assert!(!broken.check().unwrap_err().contains("hunter"));
}

/// Every setting, an edit to it, and what the edit is called.
#[test]
fn each_setting_that_differs_is_named() {
    let table: [(&str, Edit); 22] = [
        ("image", |_, c| c.image = "postgres:18.3".into()),
        ("port", |i, c| (i.port, c.port) = (5433, 5433)),
        ("host_port", |i, c| (i.port, c.host_port) = (6000, true)),
        // The same number, and yet doze also holds 127.0.0.1 at it.
        ("host_port", |_, c| c.host_port = true),
        ("protocol", |i, _| i.protocol = Transport::Both),
        ("command", |_, c| c.command = Some(vec!["x".into()])),
        ("entrypoint", |_, c| c.entrypoint = Some(vec!["x".into()])),
        ("ready", |_, c| c.ready = probe("tcp")),
        ("ready_timeout", |_, c| {
            c.ready_timeout = Some(Duration::from_secs(5));
        }),
        ("stop_timeout", |_, c| {
            c.stop_timeout = Some(Duration::from_secs(5));
        }),
        ("sleep", |_, c| (c.sleep.set, c.sleep.never) = (true, true)),
        ("platform", |_, c| c.platform = "linux/amd64".into()),
        ("user", |_, c| c.user = "x".into()),
        ("workdir", |_, c| c.workdir = "/x".into()),
        ("trust_doze_ca", |_, c| c.trust_doze_ca = false),
        ("init", |_, c| c.init = false),
        ("volume \"data\"", |_, c| c.volumes.clear()),
        ("volume \"data\"", |_, c| {
            c.volumes = vec![volume("data", "/other")];
        }),
        ("mount at /x", |_, c| c.mounts = vec![mount("/a", "/x")]),
        ("POSTGRES_PASSWORD", |_, c| {
            c.env.insert("POSTGRES_PASSWORD".into(), "other".into());
        }),
        ("POSTGRES_PASSWORD", |_, c| c.env.clear()),
        ("POSTGRES_USER", |_, c| {
            c.env.insert("POSTGRES_USER".into(), "me".into());
        }),
    ];
    for (name, edit) in table {
        let other = with(edit);
        assert_eq!(plain().differs(&other), [name]);
        assert_eq!(other.differs(&plain()), [name]);
        assert!(other.differs(&other).is_empty(), "{name}");
        #[cfg(unix)]
        other.check().unwrap();
    }
    let many = with(|_, c| {
        c.env.clear();
        c.image = "postgres:17".into();
        c.volumes.push(volume("more", "/more"));
    });
    assert_eq!(
        plain().differs(&many),
        ["image", "volume \"more\"", "POSTGRES_PASSWORD"]
    );
}

/// How a setting is spelled, and in which order, is no difference.
#[test]
fn two_spellings_of_the_same_settings_are_the_same() {
    let spelled = with(|_, c| c.image = "docker.io/library/postgres:18".into());
    assert_eq!(spelled, plain());
    assert_eq!(spelled.image(), "postgres:18");
    let (a, b) = (volume("a", "/a"), volume("b", "/b"));
    let one = with(|_, c| c.volumes = vec![a.clone(), b.clone()]);
    let two = with(|_, c| c.volumes = vec![b.clone(), a.clone()]);
    assert_eq!(one, two);
    let (a, b) = (mount("/a", "/a"), mount("/b", "/b"));
    let one = with(|_, c| c.mounts = vec![a.clone(), b.clone()]);
    let two = with(|_, c| c.mounts = vec![b.clone(), a.clone()]);
    assert_eq!(one, two);
}

#[test]
fn what_env_file_sets_is_a_setting_and_env_goes_before_it() {
    let file = std::env::temp_dir().join(format!("doze-shared-env-{}", std::process::id()));
    std::fs::write(&file, "POSTGRES_PASSWORD=file\nMORE=1\n").unwrap();
    let from = with(|_, c| c.env_file = file.display().to_string());
    std::fs::remove_file(&file).unwrap();
    assert_eq!(from.differs(&plain()), ["MORE"]);
    // Where the variables were is no setting, and a file that is not there has none.
    let gone = with(|_, c| c.env_file = file.display().to_string());
    assert_eq!(gone, plain());
    from.check().unwrap();
}

#[test]
fn they_come_back_from_json_and_make_the_container_they_were() {
    let s = with(|i, c| {
        (i.port, i.protocol, c.host_port) = (6000, Transport::Both, true);
        c.command = Some(vec!["postgres".into()]);
        c.ready = probe("tcp");
        c.ready_timeout = Some(Duration::from_millis(1500));
        c.sleep = Sleep {
            set: true,
            never: false,
            after: Duration::from_secs(60),
        };
    });
    let text = serde_json::to_string(&s).unwrap();
    let back: SharedSettings = serde_json::from_str(&text).unwrap();
    assert_eq!(back, s);
    let i = back.instance("postgres-18").unwrap();
    assert_eq!(
        (i.kind(), i.name.as_str(), i.port, i.protocol, i.enabled),
        (Kind::Container, "postgres-18", 6000, Transport::Both, true)
    );
    assert_eq!(i.sleep.after, Duration::from_secs(60));
    assert_eq!(SharedSettings::of(&i).unwrap(), s);
    assert!(back.instance("Postgres").is_err());
    // A record from before a setting was there.
    let old: SharedSettings = serde_json::from_str("{\"container\":{\"image\":\"a\"}}").unwrap();
    assert_eq!(old.image(), "a");
    assert!(serde_json::from_str::<SharedSettings>("{\"protocol\":\"quic\"}").is_err());
}

#[test]
fn settings_doze_hcl_would_not_have_allowed_are_refused() {
    let table: [(&str, Edit); 18] = [
        ("image = \"\"", |_, c| c.image = String::new()),
        ("image = \"a b\"", |_, c| c.image = "a b".into()),
        ("host_port needs a port", |_, c| c.port = 0),
        ("reached nowhere", |i, _| i.port = 0),
        ("another port", |i, _| i.port = 1),
        ("platform", |_, c| c.platform = "plan9".into()),
        ("workdir", |_, c| c.workdir = "x".into()),
        ("command is empty", |_, c| c.command = Some(vec![])),
        ("ready_timeout", |_, c| {
            c.ready_timeout = Some(Duration::ZERO);
        }),
        ("stop_timeout", |_, c| {
            c.stop_timeout = Some(Duration::from_secs(121));
        }),
        ("ready takes a probe", |_, c| c.ready = probe("x")),
        ("needs a port to probe", |i, c| {
            (i.port, c.port) = (0, 0);
            c.ready = probe("tcp");
        }),
        ("no name of a variable", |_, c| {
            c.env.insert("A=B".into(), "hunter2x".into());
        }),
        ("no name of a volume", |_, c| {
            c.volumes = vec![volume("../x", "/x")];
        }),
        ("is there twice", |_, c| {
            c.volumes = vec![volume("x", "/x"), volume("x", "/y")];
        }),
        ("mounted twice", |_, c| {
            c.mounts = vec![mount("/a", "/var/lib/postgresql/")];
        }),
        ("not a path inside", |_, c| {
            c.mounts = vec![mount("/a", "x")]
        }),
        ("not a whole path", |_, c| c.mounts = vec![mount("a", "/x")]),
    ];
    for (says, edit) in table {
        let e = with(edit).check().unwrap_err();
        assert!(e.contains(says), "{says}: {e}");
        assert!(!e.contains("hunter2x"), "{e}");
        assert!(with(edit).instance("db").is_err(), "{says}");
    }
    let mut s = plain();
    s.container.env_file = "/etc/passwd".into();
    assert!(s.check().unwrap_err().contains("env_file"));
    plain().check().unwrap();
}

#[test]
fn no_value_is_printed() {
    let s = with(|_, c| c.command = Some(vec!["--requirepass".into(), "hunter3x".into()]));
    let printed = format!("{s:?} {s:#?}");
    assert!(printed.contains("POSTGRES_PASSWORD"), "{printed}");
    assert!(printed.contains("postgres:18"), "{printed}");
    assert!(!printed.contains("hunter"), "{printed}");
}

#[test]
fn a_name_is_a_label() {
    let longest = "a".repeat(63);
    for ok in ["a", "0", "postgres-18", "a--b", &longest] {
        assert!(valid_name(ok), "{ok}");
    }
    let longer = "a".repeat(64);
    for bad in [
        "", "-a", "a-", "A", "a_b", "a.b", "a b", "é", "a/b", &longer,
    ] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn an_image_makes_a_name_of_its_last_part_and_its_tag() {
    let digest = format!("sha256:{}", "ab".repeat(32));
    for (image, name) in [
        ("postgres", "postgres"),
        ("postgres:latest", "postgres"),
        ("postgres:18", "postgres-18"),
        ("docker.io/library/postgres:18", "postgres-18"),
        ("valkey/valkey:9", "valkey-9"),
        (
            "localhost:5000/acme/some__app:1.2_Beta",
            "some-app-1-2-beta",
        ),
        (&format!("postgres:18@{digest}"), "postgres-18"),
    ] {
        assert_eq!(name_of(image).as_deref(), Some(name), "{image}");
    }
    let long = format!("postgres:{}", "x".repeat(80));
    for none in [&format!("postgres@{digest}"), "", "a b", &long] {
        assert_eq!(name_of(none), None, "{none}");
    }
}
