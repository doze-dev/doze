//! Who else uses a Mac's names. The jobs are launchd's, with paths as a Mac writes them (Windows joins its own with a
//! backslash).
#![cfg(unix)]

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
            leaves_older: false,
        },
        zone_off: false,
        homes: Ok(Vec::new()),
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
            "doze where its installer puts it",
            Box::new(|r| write(&r.join("me/.local/bin/doze"), "")),
            Some("doze ("),
        ),
        (
            "doze's AWS program on its own",
            Box::new(|r| write(&r.join("me/.local/bin/doze-aws"), "")),
            Some("doze-aws ("),
        ),
        (
            "a program that used the names, wherever it is",
            Box::new(|r| {
                write(&r.join("odd/place/doze-kafka"), "");
                let at = r.join("odd/place/doze-kafka").display().to_string();
                write(&r.join("home/names-users/doze-kafka"), &at);
            }),
            Some("doze-kafka ("),
        ),
        (
            "one that was removed since",
            Box::new(|r| write(&r.join("home/names-users/doze"), "/nowhere/doze")),
            None,
        ),
        (
            "doze in two places, once said",
            Box::new(|r| {
                write(&r.join("usr/local/bin/doze"), "");
                write(&r.join("me/.local/bin/doze"), "");
            }),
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
            "what the Finder leaves among the records",
            Box::new(|r| {
                let at = r.join("home/names-users/.DS_Store");
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(at, b"\0Bud1\xff").unwrap();
            }),
            None,
        ),
        (
            "a registry that does not read",
            Box::new(|r| write(&r.join("home/names.json"), "garbage")),
            Some("a program that cannot be told ("),
        ),
        (
            "a project's domain",
            Box::new(|r| {
                let project = r.join("shop").display().to_string();
                let domain = ["shop.test".to_owned()];
                Routes::open(&r.join("home"))
                    .record(&project, &domain)
                    .unwrap();
            }),
            Some("1 domain of doze projects"),
        ),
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
    ]
}

/// The daemon installed by one program or the other, in any version.
fn set_up() -> Vec<Row> {
    fn job(r: &Path, version: u32, by: &str) {
        let home = r.join("home").display().to_string();
        write(
            &r.join("Library/LaunchDaemons/dev.doze.netd.plist"),
            &format!(
                "{by}<key>DOZE_NETD_VERSION</key><string>{version}</string>\
                 <string>{home}/names.json</string>"
            ),
        );
        write(
            &r.join("Library/PrivilegedHelperTools/dev.doze.netd"),
            "a program",
        );
    }
    fn by(who: &str, program: &Path) -> String {
        format!(
            "<key>DOZE_NAMES_BY</key><string>{who}</string><key>DOZE_NAMES_PROGRAM</key>\
             <string>{}</string>",
            program.display()
        )
    }
    let mut rows: Vec<Row> = vec![(
        "a daemon from before it was recorded",
        Box::new(|r| job(r, 8, "")),
        Some("the older doze that set them up"),
    )];
    for version in [3, 9, 4000] {
        rows.push((
            "dzc's own, of any version",
            Box::new(move |r| job(r, version, &by("dzc", Path::new("/x/dzc")))),
            None,
        ));
        rows.push((
            "doze's, which is there",
            Box::new(move |r| {
                write(&r.join("odd/doze"), "");
                job(r, version, &by("doze", &r.join("odd/doze")));
            }),
            Some("doze ("),
        ));
        rows.push((
            "doze's, which is gone",
            Box::new(move |r| job(r, version, &by("doze", &r.join("odd/doze")))),
            None,
        ));
    }
    rows
}

/// Every single way another user shows keeps the setup, each on its own, and what is not one does not.
#[test]
fn one_other_user_is_enough_and_the_engines_own_names_are_none() {
    for (what, stage, want) in installed().into_iter().chain(serving()).chain(set_up()) {
        let dir = tempfile::tempdir().unwrap();
        stage(dir.path());
        let m = alone(dir.path());
        let places = Places {
            apps: vec![dir.path().join("Applications")],
            bins: vec![dir.path().join("me/.local/bin")],
        };
        let got = using(&m, &places);
        match want {
            Some(w) => assert!(
                got.len() == 1 && got.iter().all(|g| g.starts_with(w)),
                "{what}: {got:?}"
            ),
            None => assert!(got.is_empty(), "{what}: {got:?}"),
        }
    }
}

/// An older helper is left only to what can put its own in place of it: Doze.app or a program named doze. Every other
/// user keeps the setup at an uninstall (above) and leaves nobody waiting for a doze that is not there.
#[test]
fn only_doze_itself_is_left_an_older_helper() {
    let mut left = 0;
    for (what, stage, want) in installed().into_iter().chain(serving()).chain(set_up()) {
        let dir = tempfile::tempdir().unwrap();
        stage(dir.path());
        let places = Places {
            apps: vec![dir.path().join("Applications")],
            bins: vec![dir.path().join("me/.local/bin")],
        };
        let doze = want.is_some_and(|w| w == "the Doze app (" || w == "doze (");
        assert_eq!(doze_here(&alone(dir.path()), &places), doze, "{what}");
        left += usize::from(doze);
    }
    assert!(left >= 5, "{left}");
}

/// What `doze uninstall` leaves the names for: not doze itself, wherever it is and whatever it runs; its own programs that
/// stand alone, `dzc` and another home.
#[test]
fn a_doze_that_leaves_counts_for_nothing_and_the_others_do() {
    let rows: Vec<(&str, Stage, Option<&str>)> = vec![
        ("nothing", Box::new(|_| {}), None),
        (
            "doze, its app and a project",
            Box::new(|r| {
                write(&r.join("usr/local/bin/doze"), "");
                std::fs::create_dir_all(r.join("Applications/Doze.app")).unwrap();
                write(&r.join("home/projects/shop-1/project.json"), "{}");
            }),
            None,
        ),
        (
            "a module's program in this home",
            Box::new(|r| {
                let at = r.join("home/modules/kafka/bin/doze-kafka");
                write(&at, "");
                write(
                    &r.join("home/names-users/doze-kafka"),
                    &at.display().to_string(),
                );
            }),
            None,
        ),
        (
            "doze-aws on its own",
            Box::new(|r| write(&r.join("me/.local/bin/doze-aws"), "")),
            Some("doze-aws ("),
        ),
        (
            "dzc",
            Box::new(|r| write(&r.join("me/.local/bin/dzc"), "")),
            Some("dzc ("),
        ),
        (
            "another home, on a Mac",
            Box::new(|r| {
                let job = "<string>/other/.doze/names.json</string>";
                write(&Paths::under(r).launchd_job, job);
            }),
            Some("the doze home /other/.doze"),
        ),
        (
            "another home, on Linux",
            Box::new(|r| {
                let unit =
                    "ExecStart=/usr/local/libexec/doze-netd __doze-netd /other/.doze/names.json\n";
                write(&Paths::under(r).netd_unit, unit);
            }),
            Some("the doze home /other/.doze"),
        ),
    ];
    for (what, stage, who) in rows {
        let dir = tempfile::tempdir().unwrap();
        stage(dir.path());
        let places = Places {
            apps: vec![dir.path().join("Applications")],
            bins: vec![dir.path().join("me/.local/bin")],
        };
        let said = using_beside_doze(&alone(dir.path()), &places);
        match who {
            None => assert!(said.is_empty(), "{what}: {said:?}"),
            Some(who) => assert!(
                said.len() == 1 && said[0].starts_with(who),
                "{what}: {said:?}"
            ),
        }
    }
}
