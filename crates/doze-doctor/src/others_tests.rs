use super::*;
use doze_names::setup::{By, Daemon, Os, Paths, Setup};

/// A Mac set up by `dzc` alone, under a temporary root.
fn alone(root: &Path) -> Machine {
    Machine {
        setup: Setup {
            os: Os::Mac,
            paths: Paths::under(root),
            home: root.join("home"),
            daemon: Daemon {
                program: "/opt/homebrew/bin/dzc".into(),
                args: vec![doze_names::HELPER_ARG.into()],
            },
            user: Some((501, 20)),
            by: By::Containers,
        },
        zone_off: false,
        homes: Vec::new(),
    }
}

fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

type Stage = Box<dyn Fn(&Path)>;
/// What is on the machine, and how the one user it makes is said (none when it makes none).
type Row = (&'static str, Stage, Option<&'static str>);

/// Doze itself, installed or used.
fn installed() -> Vec<Row> {
    vec![
        ("nothing", Box::new(|_| {}), None),
        (
            "the app",
            Box::new(|r| std::fs::create_dir_all(r.join("Applications/Doze.app")).unwrap()),
            Some("the Doze app ("),
        ),
        (
            "doze on the PATH",
            Box::new(|r| write(&r.join("usr/local/bin/doze"), "")),
            Some("doze ("),
        ),
        (
            "Homebrew's doze",
            Box::new(|r| write(&r.join("opt/homebrew/bin/doze"), "")),
            Some("doze ("),
        ),
        (
            "a project",
            Box::new(|r| write(&r.join("home/projects/shop-1/project.json"), "{}")),
            Some("1 doze project"),
        ),
        (
            "an empty projects folder",
            Box::new(|r| std::fs::create_dir_all(r.join("home/projects")).unwrap()),
            None,
        ),
    ]
}

/// Names served now, and whose helper serves them.
fn serving() -> Vec<Row> {
    let me = std::process::id();
    let job = |home: &str, version: u32| {
        format!(
            "<key>DOZE_NETD_VERSION</key><string>{version}</string><string>x</string>\
             <string>{home}/names.json</string>"
        )
    };
    let names = |owner: &str, pid: u32| {
        format!(r#"{{"x.shop.doze":{{"pid":{pid},"owner":"{owner}","ip":"198.19.9.9"}}}}"#)
    };
    vec![
        (
            "a stack's name, its program alive",
            Box::new(move |r| write(&r.join("home/names.json"), &names("doze", me))),
            Some("doze (pid"),
        ),
        (
            "the same, its program gone",
            Box::new(move |r| write(&r.join("home/names.json"), &names("doze", 0))),
            None,
        ),
        (
            "a container's name",
            Box::new(move |r| write(&r.join("home/names.json"), &names("doze-containers", me))),
            None,
        ),
        (
            "another home",
            Box::new(move |r| {
                write(
                    &r.join("Library/LaunchDaemons/dev.doze.netd.plist"),
                    &job("/Users/x/.doze", 9),
                );
            }),
            Some("the doze home /Users/x/.doze"),
        ),
        (
            "a newer daemon for this home",
            Box::new(move |r| {
                let home = r.join("home").display().to_string();
                write(
                    &r.join("Library/LaunchDaemons/dev.doze.netd.plist"),
                    &job(&home, 4000),
                );
                write(
                    &r.join("Library/PrivilegedHelperTools/dev.doze.netd"),
                    "a program",
                );
            }),
            Some("a newer doze"),
        ),
    ]
}

/// Every single way another user shows keeps the setup, each on its own, and what is not one does not.
#[test]
fn one_other_user_is_enough_and_the_engines_own_names_are_none() {
    for (what, stage, want) in installed().into_iter().chain(serving()) {
        let dir = tempfile::tempdir().unwrap();
        stage(dir.path());
        let m = alone(dir.path());
        let got = using(&m, &[dir.path().join("Applications")]);
        match want {
            Some(w) => assert!(
                got.len() == 1 && got.iter().all(|g| g.starts_with(w)),
                "{what}: {got:?}"
            ),
            None => assert!(got.is_empty(), "{what}: {got:?}"),
        }
    }
}
