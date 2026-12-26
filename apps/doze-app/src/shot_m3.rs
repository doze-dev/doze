//! `doze-app shot --act …` for Settings (M3): the states a fixture's machine cannot show by itself, made up
//! (`settings::Staged`), so a shot shows the real page in each state without touching this Mac: parts not in place
//! with Repair, what stacks left behind with the danger ask, an update out, none, or GitHub unreachable.

use doze_daemon::state_folder::Runs;
use doze_desk::library::{Check, Doctor};
use doze_desk::settings::Update;
use doze_desk::settings::leftovers::{Machine, StateDir};
use gpui::{Context, Window};

use crate::settings::Staged;
use crate::shell::Root;

/// Does `act` if it is one of these; says how long to wait before the shot.
pub(crate) fn start(
    root: &mut Root,
    act: &str,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Option<u64> {
    let staged = match act {
        "repair" | "repairing" => unset(true),
        "repair-terminal" => unset(false),
        "left" | "danger" | "left-stop" | "left-many" => Staged {
            machine: Some(machine(act == "left-many")),
            admin: true,
            ..Staged::default()
        },
        "left-none" => Staged {
            machine: Some(nobodys()),
            admin: true,
            ..Staged::default()
        },
        "stale-cert" | "stale-cert-details" => stale_cert(),
        "names-off" => names_off(),
        "heal-sheet" | "heal-done" => {
            return Some(heal_sheet(root, act == "heal-done", window, cx));
        }
        "update-new" => update("0.3.0", ""),
        "update-none" => update(crate::VERSION.trim_start_matches('v'), ""),
        "update-offline" => update("", "could not reach GitHub to check"),
        // A development build, though the check read a release: told nothing of it.
        "update-dev" => Staged {
            update: Some(doze_desk::settings::update::update_of(
                "dev",
                &doze_desk::settings::update::Found {
                    latest: Some("0.3.0".into()),
                    ..Default::default()
                },
                doze_cli::install::RELEASES,
                crate::instance::zone(),
            )),
            ..Staged::default()
        },
        "run-sheet" | "run-done" => return Some(run_sheet(root, act == "run-done", window, cx)),
        _ => return None,
    };
    let s = root.pages.settings.clone()?;
    s.update(cx, |s, cx| {
        s.staged = staged;
        s.left = None;
        let at = s.section;
        s.show(at, false, cx);
        s.look(cx);
        s.check(true, cx);
        if act == "repairing" {
            s.repairing = true;
        }
        if act == "stale-cert-details" {
            s.details = vec!["https".into(), "earlier certificate".into()];
        }
        if matches!(
            act,
            "left" | "danger" | "left-stop" | "left-many" | "left-none"
        ) {
            s.scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(-10_000.)));
        }
        if matches!(act, "danger" | "left-stop") {
            s.asking = s
                .left
                .as_ref()
                .and_then(|l| l.iter().find(|x| x.danger == (act == "danger")))
                .map(|x| x.id.clone())
                .unwrap_or_default();
        }
    });
    let _ = window;
    Some(300)
}

/// A machine with its names, a domain and the PATH not in place (and a stale route), Repair offered when `admin`.
fn unset(admin: bool) -> Staged {
    // As doctor says them: a failing part with its fix, a domain line with the stack it is about.
    let check = |section: &'static str, name: &str, ok: bool, text: &str| Check {
        name: name.into(),
        ok,
        text: text.into(),
        section,
        fix: match (ok, section) {
            (true, _) => String::new(),
            (false, "names") => "doze dns-setup".into(),
            (false, _) => "doze trust".into(),
        },
        stacks: if section == "domains" && !name.starts_with("stale route ") {
            vec!["/Users/you/work/shop".into()]
        } else {
            Vec::new()
        },
        ..Check::default()
    };
    Staged {
        doctor: Some(Doctor {
            checks: vec![
                check(
                    "names",
                    "network",
                    false,
                    "the doze network daemon is not running",
                ),
                check(
                    "names",
                    "resolver route",
                    true,
                    "/etc/resolver/doze → 127.0.0.1:5323",
                ),
                check(
                    "domains",
                    "route shop.test",
                    false,
                    "/etc/resolver/shop.test missing — shop.test will not resolve here",
                ),
                check(
                    "domains",
                    "certificate authority",
                    true,
                    "trusted in the System keychain · doze local CA · expires 2036-11-01",
                ),
                check(
                    "domains",
                    "stale route old-shop.test",
                    false,
                    "no stack declares old-shop.test any more; doze trust removes its route",
                ),
                path(false),
            ],
        }),
        machine: Some(Machine {
            home: "/Users/you/.doze".into(),
            routes: vec!["old-shop.test".into()],
            admin,
            user_home: Some("/Users/you".into()),
            ..Machine::default()
        }),
        admin,
        ..Staged::default()
    }
}

/// A machine set up in full that still trusts an earlier doze certificate whose key is gone (the owner's Mac on
/// 2026-12-09), as `doze --json doctor` says it; `open`: the certificates' Details shown.
pub(crate) fn stale_cert() -> Staged {
    let fp = "7c2742e4a8c7d1f09b3e5a6c2d8f4e1b0a9c7d5e3f2a1b0c9d8e7f6a5b4c3d2e";
    let check = |name: &str, text: &str| Check {
        name: name.into(),
        ok: true,
        text: text.into(),
        section: "names",
        ..Check::default()
    };
    Staged {
        doctor: Some(Doctor {
            checks: vec![
                Check {
                    more: vec!["198.19.0.0/17 served by the doze network daemon".into()],
                    ..check("network", "the doze network daemon is running")
                },
                Check {
                    more: vec!["/etc/resolver/doze → 127.0.0.1:5323".into()],
                    ..check("resolver route", ".doze names are sent to doze's resolver")
                },
                Check {
                    more: vec![
                        "certificate in use: doze local CA · Srini-MBP · 2026-11-28".into(),
                        "valid from 2026-11-28 13:47 UTC, expires 2036-11-25".into(),
                        "SHA-256 1f6e0c9a2b7d4e83a5c1f0d9e8b7a6c5d4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9"
                            .into(),
                        "trusted in the System keychain".into(),
                    ],
                    ..check("https", "https:// names are trusted on this machine")
                },
                Check {
                    attention: true,
                    fix: format!("doze trust --forget {fp}"),
                    more: vec![
                        "earlier certificate: doze local CA · Srini-MBP · 2026-11-28".into(),
                        "valid from 2026-11-28 08:12 UTC".into(),
                        format!("SHA-256 {fp}"),
                        "trusted in the System keychain; no doze home that is known here has its key"
                            .into(),
                    ],
                    ..check(
                        "earlier certificate",
                        "An earlier doze certificate is still trusted, and no doze home that is known here has its key. \
                         Remove it to tidy up, unless you use a doze home in a temporary folder: it may be that one's.",
                    )
                },
                path(true),
            ],
        }),
        admin: true,
        ..Staged::default()
    }
}

/// Fix everything's sheet for the stale-certificate machine: the plan before it runs (the whole repair `doze dns-setup
/// --dry-run` prints, made up here), or the run's report, part by part (`done`). A shot runs nothing.
fn heal_sheet(root: &mut Root, done: bool, window: &mut Window, cx: &mut Context<Root>) -> u64 {
    use doze_desk::settings::Said;
    let st = stale_cert();
    let Some(d) = st.doctor else {
        return 0;
    };
    // Also a stack's domain not routed and the app's doze not on the PATH: all of it is one step, one password.
    let mut d = d;
    d.checks.retain(|c| c.section != "app");
    d.checks.push(Check {
        name: "route dev.market.example".into(),
        text: "/etc/resolver/dev.market.example missing".into(),
        section: "domains",
        fix: "doze trust".into(),
        stacks: vec!["/Users/you/work/market".into()],
        ..Check::default()
    });
    d.checks.push(path(false));
    let parts = doze_desk::settings::machine::parts(&d);
    let steps =
        doze_desk::settings::repair::steps_with(&parts, Some(std::path::Path::new(OWN)), false);
    // The page under the sheet is the same machine's.
    if let Some(s) = root.pages.settings.clone() {
        s.update(cx, |s, cx| {
            s.staged = stale_cert();
            let at = s.section;
            s.show(at, false, cx);
        });
    }
    root.open_admin(doze_desk::settings::Job::Repair(steps), window, cx);
    let Some(a) = root.pages.admin.clone() else {
        return 0;
    };
    a.update(cx, |v, cx| {
        crate::overlays::admin::stage(v, false, cx);
        for s in &mut v.steps {
            s.root = Some(HEAL_SCRIPT.into());
        }
        if done {
            v.lines = vec![
                Said::Run("doze dns-setup".into()),
                Said::Note("waiting for the administrator's password…".into()),
                Said::Note("macOS asks for your password in its own dialog: removing a certificate's trust".into()),
                Said::Line("· already fine: the .doze names (network daemon, repair helper, resolver route)".into()),
                Said::Line("· already fine: https:// for the names (the certificate in use, trusted)".into()),
                Said::Line("✓ fixed: the stacks' domains".into()),
                Said::Line("✓ fixed: earlier doze certificates whose key is gone".into()),
                Said::Line("✓ fixed: doze on your PATH (/usr/local/bin/doze)".into()),
            ];
            v.phase = crate::overlays::admin::Phase::Done("this machine is set up".into(), false);
        }
    });
    300
}

/// What `doze dns-setup --dry-run` prints for that machine (the fingerprint shortened for the shot).
const HEAL_SCRIPT: &str = "# remove an earlier doze certificate whose key is gone from every doze home here (doze local CA · \
Srini-MBP · 2026-11-28, valid from 2026-11-28 08:12 UTC): stop trusting it and delete it from the System keychain
security delete-certificate -Z '7c2742e4a8c7…' /Library/Keychains/System.keychain 2>/dev/null || true
# route dev.market.example to doze
mv -f '/etc/.doze-resolver-dev.market.example.tmp' '/etc/resolver/dev.market.example'
# put doze on your PATH
ln -sf '/Applications/Doze.app/Contents/MacOS/doze' /usr/local/bin/doze";

/// Where the app's own doze lives in the shots.
const OWN: &str = "/Applications/Doze.app/Contents/MacOS/doze";

/// Doctor's `path` line: a terminal finds this doze, or finds none (a warning, with the link as its fix).
fn path(found: bool) -> Check {
    let (text, fix) = if found {
        (
            "/Users/you/.local/bin/doze, this doze".to_owned(),
            String::new(),
        )
    } else {
        (
            "not on your PATH: a terminal and scripts cannot find doze".to_owned(),
            format!(
                "sudo ln -sf {OWN} {}",
                doze_desk::settings::machine::PATH_LINK
            ),
        )
    };
    Check {
        name: "doze on PATH".into(),
        ok: true,
        attention: !found,
        text,
        fix,
        section: "app",
        ..Check::default()
    }
}

/// A machine with the `.doze` names switched off (`DOZE_ZONE=off`): a neutral dot, nothing to do.
fn names_off() -> Staged {
    let mut d = Doctor::default();
    doze_desk::library::names_off(&mut d);
    d.checks.push(path(true));
    Staged {
        doctor: Some(d),
        admin: true,
        ..Staged::default()
    }
}

/// A machine where only the folder of doze's own daemon for shared containers is there. It is not left behind.
fn nobodys() -> Machine {
    let shared = StateDir {
        dir: "/Users/you/.doze/projects/shared-1a2b3c4d".into(),
        shares: true,
        ..StateDir::default()
    };
    Machine {
        dirs: vec![shared],
        routes: Vec::new(),
        ..machine(false)
    }
}

/// What a made-up machine left behind: daemons for deleted folders (ten of them when `many`), a state folder, a stale route.
fn machine(many: bool) -> Machine {
    let home = std::path::PathBuf::from("/Users/you/.doze");
    let of = |folder: &str| StateDir {
        dir: home.join(format!("projects/{folder}-1a2b3c4d")),
        project: Some(format!("/Users/you/code/{folder}").into()),
        gone: true,
        ..StateDir::default()
    };
    let daemon = |pid: u32, folder: &str| StateDir {
        runs: Runs::Daemon {
            pid,
            mark: "1762884120.5".into(),
        },
        up: "up 3d".into(),
        services: vec!["api".into(), "db".into(), "web".into()],
        ..of(folder)
    };
    let mut dirs = vec![daemon(4182, "old-shop")];
    let more = if many { 9 } else { 1 };
    dirs.extend((0..more).map(|i| daemon(4190 + i, &format!("old-blog-{i}"))));
    dirs.push(StateDir {
        size: "36 MB".into(),
        name: "p5".into(),
        used: "21d ago".into(),
        project: None,
        gone: false,
        ..of("p5")
    });
    dirs.push(StateDir {
        size: "412 MB".into(),
        ..of("old-notes")
    });
    Machine {
        dirs,
        routes: vec!["old-shop.test".into()],
        admin: true,
        user_home: Some("/Users/you".into()),
        home,
    }
}

fn update(latest: &str, error: &str) -> Staged {
    let current = "0.2.1".to_owned();
    Staged {
        update: Some(Update {
            newer: doze_module_proto::version::newer(latest, &current),
            latest: latest.into(),
            published: if latest.is_empty() {
                String::new()
            } else {
                "10 Nov 2026".into()
            },
            url: "https://github.com/doze-dev/doze/releases/latest".into(),
            error: error.into(),
            checked: if error.is_empty() {
                "14:05".into()
            } else {
                String::new()
            },
            current,
            dev: false,
        }),
        ..Staged::default()
    }
}

/// The run sheet over Settings › Machine: Repair's plan for a machine with its parts not in place, before it runs, or
/// after a run that printed and ended well (made up: a shot runs nothing).
fn run_sheet(root: &mut Root, ran: bool, window: &mut Window, cx: &mut Context<Root>) -> u64 {
    let steps = vec![
        doze_desk::settings::Step {
            what: "the .doze names".into(),
            dir: None,
            args: vec!["dns-setup".into()],
            script: String::new(),
            prune: false,
        },
        doze_desk::settings::Step {
            what: "shop's domains".into(),
            dir: Some(std::env::temp_dir().join("shop")),
            args: vec!["trust".into()],
            script: String::new(),
            prune: false,
        },
        doze_desk::settings::Step {
            what: "put doze on your PATH".into(),
            dir: None,
            args: Vec::new(),
            script: "mkdir -p /usr/local/bin\nln -sf '/Applications/Doze.app/Contents/MacOS/doze' /usr/local/bin/doze"
                .into(),
            prune: false,
        },
    ];
    root.open_admin(doze_desk::settings::Job::Repair(steps), window, cx);
    if let Some(a) = root.pages.admin.clone() {
        a.update(cx, |v, cx| crate::overlays::admin::stage(v, ran, cx));
    }
    300
}
