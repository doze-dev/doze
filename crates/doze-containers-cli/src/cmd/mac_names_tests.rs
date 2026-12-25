//! `.doze` names with `dzc` alone, on a stand-in Mac: every state it can be found in and every way a person can answer.
//! No file outside a temporary root, no launchd, no keychain and no password is touched: doze-names' stand-ins read the
//! very scripts root would run.

use super::Mac;
use crate::{Invocation, Terminals};
use doze_containers_view::Here;
use doze_doctor::Machine;
use doze_names::fixd::{Reply, Verb};
use doze_names::fixd_client::Asked;
use doze_names::setup::{By, Daemon, Os, Paths, Plan, Refused, Setup, fake};
use doze_names::trust_store::fake as store;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a person does when asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Yes,
    No,
    /// Yes, and then no password.
    NoPassword,
    /// Yes and the password, and macOS's own window closed.
    ClosesTheWindow,
    /// No terminal: a script, a CI job.
    Nobody,
}

pub(super) struct Stand {
    pub(super) root: PathBuf,
    answer: Cell<Answer>,
    asked: Cell<usize>,
    /// What each password was asked for.
    plans: RefCell<Vec<String>>,
    repairs: RefCell<Vec<Verb>>,
}

impl Stand {
    pub(super) fn machine(&self, home: &Path) -> Machine {
        self.machine_by(home, By::Containers)
    }

    /// The Mac as `by` sees it. The program is this test, which carries this build's id.
    fn machine_by(&self, home: &Path, by: By) -> Machine {
        Machine {
            setup: Setup {
                os: Os::Mac,
                paths: Paths::under(&self.root),
                home: home.to_path_buf(),
                daemon: Daemon {
                    program: std::env::current_exe().unwrap(),
                    args: vec![doze_names::HELPER_ARG.into()],
                },
                user: Some((501, 20)),
                by,
            },
            zone_off: false,
            homes: Vec::new(),
        }
    }

    pub(super) fn here(&self, home: &Path) -> Here {
        Here::read(home, &Paths::under(&self.root).resolver_dir)
    }

    pub(super) fn answer(&self) -> Option<bool> {
        self.asked.set(self.asked.get() + 1);
        match self.answer.get() {
            Answer::Nobody => panic!("nobody is there, and was asked"),
            a => Some(a != Answer::No),
        }
    }

    pub(super) fn run(&self, home: &Path, plan: &Plan, what: &str) -> Result<(), Refused> {
        self.plans.borrow_mut().push(what.to_owned());
        let applied = |script: &str| store::with(|s| s.apply(script)).unwrap().unwrap();
        if self.answer.get() == Answer::NoPassword {
            return Err(Refused::Cancelled);
        }
        applied(&plan.as_user_before);
        fake::apply(&self.machine(home).setup, &self.root, &plan.script).unwrap();
        applied(&plan.script);
        if self.answer.get() == Answer::ClosesTheWindow && !plan.as_user.trim().is_empty() {
            return Err(Refused::Dialog {
                why: "the window was closed".into(),
                after_root: true,
            });
        }
        applied(&plan.as_user);
        Ok(())
    }

    pub(super) fn repair(&self, verb: Verb) -> Asked {
        self.repairs.borrow_mut().push(verb);
        let route = Paths::under(&self.root).resolver_dir.join("doze");
        match verb {
            Verb::ZoneRoute => std::fs::write(route, "nameserver 127.0.0.1\nport 5323\n").unwrap(),
            _ => doze_names::listen::pretend_served(Some(true)),
        }
        Asked::Done(Reply::of(Some(verb), &Ok("did it".into())))
    }
}

/// `s` with its colours taken off.
fn plain(s: &str) -> String {
    let mut parts = s.split('\u{1b}');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        out.push_str(p.split_once('m').map_or(p, |(_, rest)| rest));
    }
    out
}

/// A Mac with `dzc` and an engine set, names as `dzc` finds them.
struct Names(Mac, PathBuf);

impl Drop for Names {
    fn drop(&mut self) {
        doze_names::listen::pretend_served(None);
        let _ = store::take();
    }
}

impl Names {
    fn new(tag: &str) -> Names {
        let mut mac = Mac::new(tag);
        let set = mac.set("0.3.0", "aaaaaaaaaaaaaaaa");
        mac.stand.names = Some(Stand {
            root: mac.sets.parent().unwrap().join("mac"),
            answer: Cell::new(Answer::Yes),
            asked: Cell::new(0),
            plans: RefCell::default(),
            repairs: RefCell::default(),
        });
        doze_names::listen::pretend_served(Some(false));
        store::install(store::Store::default());
        Names(mac, set)
    }

    fn stand(&self) -> &Stand {
        self.0.stand.names.as_ref().unwrap()
    }

    /// `args` typed by a person who gives `answer`; what was said, on both streams.
    fn typed(&self, answer: Answer, args: &[&str]) -> (u8, String) {
        self.stand().answer.set(answer);
        self.stand().asked.set(0);
        let tty = answer != Answer::Nobody;
        let term = Terminals {
            stdin: tty,
            stdout: tty,
            stderr: tty,
        };
        let (code, out, err) = self.0.at(term, &Invocation::dzc(), args);
        (code, plain(&format!("{err}{out}")))
    }

    fn install(&self, answer: Answer) -> (u8, String) {
        self.typed(
            answer,
            &["install", "--from", &self.1.display().to_string()],
        )
    }

    /// Every file of the stand-in Mac, and what its keychain holds.
    fn snapshot(&self) -> (BTreeMap<PathBuf, Vec<u8>>, String) {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.insert(e.path(), std::fs::read(e.path()).unwrap());
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(&self.stand().root, &mut files);
        (files, store::with(|s| format!("{s:?}")).unwrap())
    }

    fn plans(&self) -> Vec<String> {
        self.stand().plans.borrow_mut().drain(..).collect()
    }

    fn paths(&self) -> Paths {
        Paths::under(&self.stand().root)
    }

    /// doze's own `dns-setup` for `home`.
    fn doze_sets_up(&self, home: &Path) {
        let m = self.stand().machine_by(home, By::Doze);
        let mut r = doze_doctor::repair::plan(&m, None);
        r.prepare(&m).unwrap();
        self.stand().answer.set(Answer::Yes);
        self.stand().run(home, &r.one().unwrap(), "doze").unwrap();
        self.plans();
    }

    /// The installed job's version made `version`, its program another's.
    fn from_version(&self, version: &str) {
        let p = self.paths();
        let job = std::fs::read_to_string(&p.launchd_job).unwrap();
        let ours = format!(
            "<string>{}</string></dict>",
            doze_names::netd::VERSION_DARWIN
        );
        assert!(job.contains(&ours), "{job}");
        std::fs::write(
            &p.launchd_job,
            job.replace(&ours, &format!("<string>{version}</string></dict>")),
        )
        .unwrap();
        let id = format!("{:016x};", 0x0123_4567_89ab_cdef_u64);
        std::fs::write(&p.helper, ["DOZE-NETD", "-BUILD=", &id].concat()).unwrap();
    }

    fn arrange(&self, was: Was) {
        let home = self.0.home.clone();
        let route = self.paths().resolver_dir.join("doze");
        match was {
            Was::Nothing => {}
            Was::Doze => self.doze_sets_up(&home),
            Was::DozeOtherBuild => {
                self.doze_sets_up(&home);
                self.from_version(doze_names::netd::VERSION_DARWIN);
            }
            Was::DozeOlder => {
                self.doze_sets_up(&home);
                self.from_version("3");
            }
            Was::DozeNewer => {
                self.doze_sets_up(&home);
                self.from_version("4000");
            }
            Was::RouteOnly => {
                self.doze_sets_up(&home);
                let p = self.paths();
                for f in [&p.launchd_job, &p.fixd_job, &p.helper] {
                    std::fs::remove_file(f).unwrap();
                }
                doze_names::listen::pretend_served(Some(false));
            }
            Was::StaleRoute => {
                self.doze_sets_up(&home);
                std::fs::write(&route, "nameserver 127.0.0.1\nport 9\n").unwrap();
            }
            Was::NotTrusted => {
                self.doze_sets_up(&home);
                store::install(store::Store::default());
            }
            Was::AnotherHome => {
                self.doze_sets_up(&home.with_file_name("other-doze"));
                doze_names::listen::pretend_served(Some(false));
            }
        }
    }
}

/// What `dzc install` finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Was {
    Nothing,
    Doze,
    DozeOtherBuild,
    DozeOlder,
    DozeNewer,
    RouteOnly,
    StaleRoute,
    NotTrusted,
    AnotherHome,
}

const EVERY: [Was; 9] = [
    Was::Nothing,
    Was::Doze,
    Was::DozeOtherBuild,
    Was::DozeOlder,
    Was::DozeNewer,
    Was::RouteOnly,
    Was::StaleRoute,
    Was::NotTrusted,
    Was::AnotherHome,
];

/// The whole table: every state × every answer. The engine is installed in all of them; the Mac changes only on a yes
/// with a password; what Doze set up whole is not touched; and the same command again asks nothing once names are on.
#[test]
fn install_from_every_state_with_every_answer() {
    let answers = [
        Answer::Yes,
        Answer::No,
        Answer::NoPassword,
        Answer::ClosesTheWindow,
        Answer::Nobody,
    ];
    for (i, was) in EVERY.into_iter().enumerate() {
        for (k, answer) in answers.into_iter().enumerate() {
            let n = Names::new(&format!("nt{i}{k}"));
            n.arrange(was);
            let before = n.snapshot();
            let at = format!("{was:?}, {answer:?}");
            let (code, said) = n.install(answer);
            assert_eq!(n.0.copies().len(), 1, "{at}: the engine is in: {said}");
            let whole = matches!(was, Was::Doze | Was::DozeOtherBuild | Was::DozeNewer);
            let offered = !whole && was != Was::AnotherHome;
            assert_eq!(
                n.stand().asked.get(),
                usize::from(offered && answer != Answer::Nobody),
                "{at}"
            );
            let ran = offered && !matches!(answer, Answer::No | Answer::Nobody);
            assert_eq!(
                n.plans().len(),
                usize::from(ran),
                "{at}: one password or none"
            );
            if !ran || answer == Answer::NoPassword {
                assert_eq!(n.snapshot(), before, "{at}: nothing changed");
            }
            if whole {
                assert_eq!(code, 0, "{at}: {said}");
                assert!(said.contains("already set up on this Mac"), "{at}: {said}");
            } else if was == Was::AnotherHome {
                assert!(
                    code == 0 && said.contains("names were not set up"),
                    "{at}: {said}"
                );
                assert!(!said.contains("[y/N]"), "{at}: {said}");
            } else {
                match answer {
                    Answer::Yes => {
                        assert!(code == 0 && said.contains("names are on"), "{at}: {said}")
                    }
                    Answer::No | Answer::Nobody => {
                        assert!(
                            code == 0 && said.contains("dzc doctor turns names on"),
                            "{at}: {said}"
                        );
                    }
                    // Nothing of the certificate was missing: macOS had no window to show.
                    Answer::ClosesTheWindow if !matches!(was, Was::Nothing | Was::NotTrusted) => {
                        assert!(code == 0 && said.contains("names are on"), "{at}: {said}");
                    }
                    Answer::ClosesTheWindow => {
                        assert!(
                            code == 0 && said.contains("https:// is not trusted here"),
                            "{at}: {said}"
                        );
                    }
                    Answer::NoPassword => {
                        assert!(
                            code != 0 && said.contains("names were not set up"),
                            "{at}: {said}"
                        );
                    }
                }
            }
            let here = n.stand().here(&n.0.home);
            if matches!(answer, Answer::Yes | Answer::ClosesTheWindow) && was != Was::AnotherHome {
                assert!(here.named(), "{at}: names work: {said}");
            }
            if answer == Answer::Yes && offered {
                let (code, said) = n.install(Answer::Yes);
                assert!(
                    code == 0 && said.contains("already set up on this Mac"),
                    "{at} again: {said}"
                );
                assert_eq!(
                    (n.stand().asked.get(), n.plans().len()),
                    (0, 0),
                    "{at}: again asks nothing"
                );
            }
        }
    }
}

/// The first plain `dzc` says how, asks nothing and changes nothing; a dry run shows the script and runs none.
#[test]
fn the_first_dzc_and_a_dry_run_ask_nothing() {
    let n = Names::new("nhint");
    *n.0.stand.assets.borrow_mut() = Some(n.1.display().to_string());
    let before = n.snapshot();
    let (_, said) = n.typed(Answer::Yes, &["status"]);
    assert!(said.contains("set up for you"), "{said}");
    assert!(
        said.contains("dzc doctor turns them on (one password)"),
        "{said}"
    );
    let (code, said) = n.typed(Answer::Yes, &["install", "--dry-run"]);
    assert_eq!(code, 0, "{said}");
    for shown in ["then it would ask", "dev.doze.netd", "resolver"] {
        assert!(said.contains(shown), "{shown}: {said}");
    }
    assert_eq!((n.stand().asked.get(), n.plans().len()), (0, 0));
    assert_eq!(n.snapshot(), before);
    assert!(
        !n.0.home.join("ca").exists(),
        "no certificate is made by looking"
    );
}

/// Names turned on later with `dzc doctor`, put right with no password after, and only looked at by `--quick`.
#[test]
fn doctor_offers_what_was_declined_and_repairs_without_a_password() {
    let n = Names::new("ndoc");
    let (_, said) = n.install(Answer::No);
    assert!(said.contains("names are off"), "{said}");
    let (_, said) = n.typed(Answer::Yes, &["doctor", "--quick"]);
    assert!(
        said.contains("not set up: containers are shown at localhost"),
        "{said}"
    );
    assert_eq!(n.stand().asked.get(), 0, "--quick only looks");
    let (_, said) = n.typed(Answer::Nobody, &["doctor"]);
    assert!(said.contains("not set up"), "{said}");
    let (_, said) = n.typed(Answer::Yes, &["doctor"]);
    assert!(
        said.contains("Turn names on?") && said.contains("names are on"),
        "{said}"
    );
    assert_eq!(n.plans(), ["turn .doze names on"]);
    std::fs::remove_file(n.paths().resolver_dir.join("doze")).unwrap();
    assert!(!n.stand().here(&n.0.home).named());
    let (_, said) = n.typed(Answer::Nobody, &["doctor"]);
    assert!(said.contains("fixed: resolver route"), "{said}");
    assert_eq!(*n.stand().repairs.borrow(), [Verb::ZoneRoute]);
    assert!(n.stand().here(&n.0.home).named());
    assert!(n.plans().is_empty(), "no password for it");
}

/// Taken away by `dzc uninstall` only when nobody else uses it, whichever came first and whichever goes first.
#[test]
fn uninstall_takes_names_away_only_when_nobody_else_uses_them() {
    type Stage = fn(&Names);
    let app: Stage =
        |n| std::fs::create_dir_all(n.stand().root.join("Applications/Doze.app")).unwrap();
    let project: Stage = |n| {
        let dir = n.0.home.join("projects/shop-1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("project.json"), "{}").unwrap();
    };
    let nobody: Stage = |_| {};
    let rows: [(&str, Stage, Option<&str>); 3] = [
        ("nobody", nobody, None),
        ("the app", app, Some("the Doze app")),
        ("a project", project, Some("1 doze project")),
    ];
    for (i, (who, stage, kept)) in rows.into_iter().enumerate() {
        for (k, doze_first) in [false, true].into_iter().enumerate() {
            let n = Names::new(&format!("nu{i}{k}"));
            if doze_first {
                n.doze_sets_up(&n.0.home.clone());
            }
            n.install(Answer::Yes);
            n.plans();
            stage(&n);
            let at = format!("{who}, doze first: {doze_first}");
            let before = n.snapshot();
            let (_, said) = n.typed(Answer::Yes, &["uninstall", "--dry-run"]);
            assert_eq!(
                said.contains("would take the .doze names away too"),
                kept.is_none(),
                "{at}: {said}"
            );
            assert_eq!(n.snapshot(), before, "{at}: a dry run changes nothing");
            let (code, said) = n.typed(Answer::Yes, &["uninstall"]);
            assert_eq!(code, 0, "{at}: {said}");
            if let Some(who) = kept {
                assert!(
                    said.contains("stay set up") && said.contains(who),
                    "{at}: {said}"
                );
                assert_eq!(n.snapshot(), before, "{at}");
                assert!(n.plans().is_empty(), "{at}: no password");
            } else {
                assert!(said.contains("are gone from this Mac too"), "{at}: {said}");
                assert_eq!(n.plans(), ["take the .doze names away"], "{at}");
                let p = n.paths();
                for f in [&p.launchd_job, &p.fixd_job, &p.helper] {
                    assert!(!f.exists(), "{at}: {}", f.display());
                }
                assert!(!n.0.home.join("ca/root.key").exists(), "{at}");
                let (code, said) = n.typed(Answer::Yes, &["uninstall"]);
                assert!(
                    code != 0 && said.contains("already uninstalled"),
                    "{at}, twice: {said}"
                );
            }
        }
    }
}

/// With no one to ask for the password, or a password refused, the setup stays and it is said how to finish; the same
/// command, typed again with no engine left, finishes it.
#[test]
fn an_uninstall_without_the_password_can_be_finished_later() {
    for (tag, first) in [("nl1", Answer::Nobody), ("nl2", Answer::NoPassword)] {
        let n = Names::new(tag);
        n.install(Answer::Yes);
        n.plans();
        let before = n.snapshot();
        let (code, said) = n.typed(first, &["uninstall"]);
        assert_eq!(code, 0, "{said}");
        assert!(
            said.contains("still set up") && said.contains("dzc uninstall in a terminal"),
            "{said}"
        );
        assert_eq!(n.snapshot(), before);
        assert!(n.0.copies().is_empty(), "the engine went");
        let (code, said) = n.typed(Answer::Yes, &["uninstall"]);
        assert!(
            code == 0 && said.contains("are gone from this Mac too"),
            "{said}"
        );
        assert!(!n.paths().launchd_job.exists());
    }
}
