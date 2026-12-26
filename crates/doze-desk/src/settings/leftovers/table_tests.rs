//! Every state a daemon, a state folder and a route can be in: a person is asked only about what is proven to be this
//! home's, is not on its way up or down, and is no stack's.
//!
//! Every state a route can be in, against doze-names' verdict: Settings › Left behind offers
//! exactly what doze-names calls doze's and unneeded, and doctor and `doze trust` (one request, doctor's) read the
//! same. A temporary home and a resolver folder of its own; nothing touches the machine.
//! doze's authority is in every one of them, and no state offers it for removal.

use std::path::{Path, PathBuf};

use doze_doctor::domains::{Source, StackDomains, request_with};

use super::tests::{Says, id_of, ours, routes_of};
use super::{Asks, Leftover, find, found_twice, gather_with, summary};
use std::time::Duration;

/// How a home shows itself in a daemon's environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Env {
    This,
    Other,
    /// The system does not show it.
    Hidden,
}

/// What this home has in the daemon's state folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Nothing,
    /// Its pid file alone.
    Pid,
    /// The project's record as well: Home lists it, now or at its next look.
    Record,
}

/// Whether a daemon that is so is offered.
fn daemon_row(env: Env, kept: Kept, age: u64) -> bool {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let config = tmp.path().join("work/doze.hcl");
    let key = doze_projects::StackKey::for_config(&home, &config);
    std::fs::create_dir_all(home.join("projects")).unwrap();
    // This process stands for the daemon, so that its pid file names one that is there.
    let pid = std::process::id();
    if kept != Kept::Nothing {
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.pid_file(), format!("{pid}\n")).unwrap();
    }
    if kept == Kept::Record {
        let project = serde_json::json!({
            "schema": doze_projects::SCHEMA, "name": "work", "config": config
        });
        std::fs::write(key.record(), project.to_string()).unwrap();
    }
    let ps = daemon(pid, &config);
    let says = Says {
        home: match env {
            Env::This => Some(home.to_string_lossy().into_owned()),
            Env::Other => Some("/tmp/a-tests-home".to_owned()),
            Env::Hidden => None,
        },
        age: Duration::from_secs(age),
    };
    let routes = routes_of(&home, &tmp.path().join("resolver"));
    let items = find(&gather_with(&[], (&ps, &says), &routes));
    let ids: Vec<&str> = items.iter().map(|l| l.id.as_str()).collect();
    assert!(ids.is_empty() || ids == [id_of(pid)], "{ids:?}");
    !ids.is_empty()
}

/// A daemon as `ps` lists it.
fn daemon(pid: u32, config: &Path) -> String {
    format!(
        "{pid} 1 Fri Nov  6 20:00:00 2026 /usr/local/bin/doze __daemon --config {}\n",
        config.display()
    )
}

/// Another home's daemon is somebody's work, one that just started may not be recorded yet, and one of a recorded project is
/// a stack's. One whose home cannot be told is not offered either.
#[test]
fn a_daemon_is_offered_only_when_it_is_proven_ours_and_no_stacks() {
    const YOUNG: u64 = 29;
    const OLD: u64 = 30;
    for env in [Env::This, Env::Other, Env::Hidden] {
        for kept in [Kept::Nothing, Kept::Pid, Kept::Record] {
            let ours = env == Env::This || (env == Env::Hidden && kept == Kept::Pid);
            let want = ours && kept != Kept::Record;
            assert_eq!(daemon_row(env, kept, OLD), want, "{env:?}, {kept:?}");
            assert!(!daemon_row(env, kept, YOUNG), "{env:?}, {kept:?}, young");
        }
    }
}

/// The two daemons of the owner's screenshot (2026-12-26), each with the home it was started with.
struct Two(String);

impl Asks for Two {
    fn mark(&self, pid: u32) -> Option<String> {
        Some(format!("{pid}.1"))
    }
    fn var(&self, pid: u32, name: &str) -> Option<String> {
        match (pid, name) {
            // The app starts its daemons with no DOZE_HOME of its own.
            (201, "HOME") => Some(self.0.clone()),
            (202, "DOZE_HOME") => Some("/private/tmp/try/home".to_owned()),
            (202, "HOME") => Some("/private/tmp/try".to_owned()),
            _ => None,
        }
    }
    fn age(&self, _: u32) -> Option<Duration> {
        Some(Duration::from_secs(600))
    }
}

/// "Clean up 2" offered to stop doze's own daemon for shared containers, whose doze.hcl is never there, and the daemon of
/// somebody's test in another home, whose doze.hcl was. Neither is left behind.
#[test]
fn the_shared_daemon_and_another_homes_make_an_empty_list() {
    let tmp = tempfile::tempdir().unwrap();
    let person = tmp.path().join("you");
    let home = person.join(".doze");
    std::fs::create_dir_all(home.join("projects")).unwrap();
    let theirs = tmp.path().join("try/stack/doze.hcl");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, "").unwrap();
    let ps = daemon(201, &doze_projects::shared::config(&home)) + &daemon(202, &theirs);
    let routes = routes_of(&home, &tmp.path().join("resolver"));
    let says = Two(person.to_string_lossy().into_owned());
    let m = gather_with(&[], (&ps, &says), &routes);
    assert_eq!(m.procs.len(), 2);
    let items = find(&m);
    assert_eq!(items, []);
    assert!(summary(&items).starts_with("nothing: "));
}

/// The app's list may be from before a stack started, or empty as the app starts: the record on the disk is looked at too.
/// A folder asks for a decision only when something is in it that no stack has.
#[test]
fn a_folder_is_offered_only_with_data_that_no_stack_has() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let make = |name: &str, files: &[(&str, &str)]| {
        let dir = home.join("projects").join(name);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
    };
    let me = std::process::id().to_string();
    make("recorded-1", &[("project.json", "{}"), ("db", "x")]);
    make("starting-1", &[("run/doze.pid", &me), ("db", "x")]);
    make("shared-1", &[("shares.json", "{}")]);
    make("empty-1", &[("run/doze.daemon.lock", "")]);
    make("crashed-1", &[("run/doze.pid", "999999999"), ("db", "x")]);
    make("old-1", &[("db", "x")]);
    let routes = routes_of(&home, &tmp.path().join("resolver"));
    let items = find(&gather_with(&[], ("", &Says::of(&home)), &routes));
    let of = |l: &Leftover| Path::new(&l.id).file_name().unwrap().to_owned();
    let names: Vec<_> = items.iter().map(of).collect();
    assert_eq!(names, ["crashed-1", "old-1"]);
}

/// One look is no proof: what starts or stops is out of step for a moment.
#[test]
fn nothing_is_left_behind_by_one_look() {
    let of = |id: &str| Leftover {
        id: id.to_owned(),
        ..Leftover::default()
    };
    let (a, b, reused) = (of("pid:7:1.0"), of("dir:/x"), of("pid:7:2.0"));
    let both = [a.clone(), b];
    assert_eq!(found_twice(&[], &both), [], "the first look");
    let one = std::slice::from_ref(&a);
    assert_eq!(found_twice(one, &both), one);
    assert_eq!(found_twice(&both, &[]), [], "it is gone");
    assert_eq!(found_twice(one, &[reused]), [], "another process");
}

const DOMAIN: &str = "dev.acme.test";

/// The project folder that recorded the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Folder {
    DozeHcl,
    /// Started with `-c other.hcl`.
    OtherHcl,
    /// There, and cannot be read now.
    Unreadable,
    /// On a disk that is not mounted: the folder and its parent are missing.
    Unmounted,
    /// Deleted: its parent is there, it is not.
    Gone,
}

/// The domain's resolver file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum File {
    /// doze's, to this zone's resolver.
    Ours,
    /// doze's text, to another port (another home's resolver, an older doze): not this zone's route.
    OtherPort,
    /// Someone else's (a dnsmasq on port 53).
    Foreign,
}

impl Folder {
    fn claims(self) -> bool {
        self != Folder::Gone
    }

    /// Makes the folder under `root`, as this state has it; its path.
    fn make(self, root: &Path) -> PathBuf {
        let dir = match self {
            Folder::Unmounted => root.join("Volumes/ext/acme"),
            _ => root.join("work/acme"),
        };
        std::fs::create_dir_all(root.join("work")).unwrap();
        match self {
            Folder::DozeHcl | Folder::Unreadable => {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("doze.hcl"), "").unwrap();
            }
            Folder::OtherHcl => {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("other.hcl"), "").unwrap();
            }
            Folder::Unmounted | Folder::Gone => {}
        }
        if self == Folder::Unreadable {
            lock(&dir, true);
        }
        dir
    }
}

/// Takes a folder's permissions away (or gives them back, so the temporary folder can go).
#[cfg(unix)]
fn lock(dir: &Path, locked: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if locked { 0o000 } else { 0o755 };
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn lock(_: &Path, _: bool) {}

impl File {
    fn text(self) -> String {
        match self {
            File::Ours => ours(),
            File::OtherPort => "nameserver 127.0.0.1\nport 59999\n".into(),
            File::Foreign => "nameserver 127.0.0.1\n".into(),
        }
    }
}

/// One row: what doze-names says, what Left behind offers, what doctor and `doze trust` would do.
fn row(folder: Folder, file: File) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let resolver = tmp.path().join("resolver");
    std::fs::create_dir_all(home.join("ca")).unwrap();
    std::fs::create_dir_all(&resolver).unwrap();
    std::fs::write(home.join("ca/root.crt"), "x").unwrap();
    let dir = folder.make(tmp.path());
    let rec = serde_json::json!({ DOMAIN: [dir.to_string_lossy()] });
    std::fs::write(home.join("routes.json"), rec.to_string()).unwrap();
    std::fs::write(resolver.join(DOMAIN), file.text()).unwrap();
    let routes = routes_of(&home, &resolver);
    let case = format!("{folder:?}, {file:?}");

    // doze-names' verdict, as the table says it should be.
    let verdict = doze_names::leftovers::of(&routes);
    let stale = !folder.claims() && file == File::Ours;
    assert_eq!(verdict.routes.contains(&DOMAIN.to_owned()), stale, "{case}");
    assert_eq!(verdict.routes.len(), usize::from(stale), "{case}");

    // Left behind offers exactly that.
    let items = find(&gather_with(&[], ("", &Says::of(&home)), &routes));
    let offered: Vec<String> = items
        .iter()
        .filter_map(|l| l.id.strip_prefix("route:").map(str::to_owned))
        .collect();
    assert_eq!(offered, verdict.routes, "{case}");
    // doze's authority is never offered, in any state (owner, 2026-12-13).
    assert!(!items.iter().any(|l| l.id == "ca:"), "{case}");

    // Doctor's and `doze trust`'s request prunes the same routes, and keeps every route a project may still mean.
    let none = StackDomains {
        dir: String::new(),
        domains: Vec::new(),
        source: Source::Recorded,
    };
    let req = request_with(&routes, &none, None);
    assert_eq!(req.prune, verdict.routes, "{case}");
    let keep = routes.keep(&[], &req.prune);
    assert_eq!(keep.contains(&DOMAIN.to_owned()), folder.claims(), "{case}");
    // Doctor never says the authority is left behind either.
    let said = doze_doctor::leftovers::checks_with(&routes)
        .iter()
        .any(|c| c.name == "leftovers: certificate authority");
    assert!(!said, "{case}");

    if folder == Folder::Unreadable {
        lock(&dir, false);
    }
}

#[test]
fn left_behind_offers_what_doze_names_says_and_doctor_and_trust_agree() {
    let mut folders = vec![
        Folder::DozeHcl,
        Folder::OtherHcl,
        Folder::Unmounted,
        Folder::Gone,
    ];
    // An unreadable folder needs permissions to take away, and a reader they bind (root reads anything).
    if cfg!(unix) && doze_os::process::uid() != 0 {
        folders.push(Folder::Unreadable);
    }
    for folder in folders {
        for file in [File::Ours, File::OtherPort, File::Foreign] {
            row(folder, file);
        }
    }
}
