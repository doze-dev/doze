#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::docker::DEFAULT_SOCKET;

const DZC: Invocation = Invocation::DZC;

/// Every holder a path can name.
const HOLDERS: [Holder; 10] = [
    Holder::None,
    Holder::Doze,
    Holder::DockerDesktop,
    Holder::OrbStack,
    Holder::Colima,
    Holder::RancherDesktop,
    Holder::Podman,
    Holder::Lima,
    Holder::DockerEngine,
    Holder::Unknown,
];
const INSTALLED: [Installed; 3] = [Installed::Yes, Installed::No, Installed::Unknown];

fn socket(holder: Holder, link: bool, live: bool) -> DefaultSocket {
    DefaultSocket {
        path: DEFAULT_SOCKET.into(),
        holder,
        target: link.then(|| "/Users/me/.docker/run/docker.sock".to_owned()),
        live,
    }
}

fn plain(lines: &[Line]) -> Vec<String> {
    lines.iter().map(Line::plain).collect()
}

/// The table, cell by cell: every holder × link or real file × answering or not × installed, not, or not
/// known (120 cells). The expectation is written out here by the table's rows, not by the code's branches.
#[test]
fn the_state_table_cell_by_cell() {
    let mut cells = 0;
    for holder in HOLDERS {
        for link in [true, false] {
            for live in [true, false] {
                for inst in INSTALLED {
                    let want = match (holder, link, live, inst) {
                        // absent: take
                        (Holder::None, ..) => Decision::Take { leftover: None },
                        // ours: nothing to do
                        (Holder::Doze, ..) => Decision::AlreadyOurs,
                        // another runtime's (or anyone's), something answers: refuse
                        (_, _, true, _) => Decision::Refuse(Refusal::Live),
                        // a link of unknown origin, or a real socket file, nothing answers: never guess
                        (Holder::Unknown, ..) | (_, false, false, _) => {
                            Decision::Refuse(Refusal::UnknownOrigin)
                        }
                        // a named runtime's link, nothing answers, not installed: a leftover, taken
                        (h, true, false, Installed::No) => Decision::Take { leftover: Some(h) },
                        // a named runtime's link, nothing answers, installed or not known: it would come back
                        (_, true, false, Installed::Yes | Installed::Unknown) => {
                            Decision::Refuse(Refusal::WouldComeBack)
                        }
                    };
                    let s = socket(holder, link, live);
                    assert_eq!(
                        decide(&s, inst),
                        want,
                        "{holder:?} link={link} live={live} {inst:?}"
                    );
                    // Idempotence: the same facts decide the same, and deciding changes nothing it reads.
                    assert_eq!(decide(&s, inst), decide(&s, inst));
                    cells += 1;
                }
            }
        }
    }
    assert_eq!(cells, 120);
}

/// No cell takes a socket from a runtime that is installed, may be installed, or answers: there is no force.
#[test]
fn nothing_is_taken_from_a_runtime_that_is_or_may_be_there() {
    for holder in HOLDERS {
        for link in [true, false] {
            for live in [true, false] {
                for inst in INSTALLED {
                    if let Decision::Take { leftover: Some(_) } =
                        decide(&socket(holder, link, live), inst)
                    {
                        assert!(
                            link && !live && inst == Installed::No,
                            "{holder:?} link={link} live={live} {inst:?} was taken"
                        );
                    }
                }
            }
        }
    }
}

/// Installed is decided from what was found: anything found is installed; unsure is not "a leftover".
#[test]
fn installed_needs_everything_looked_for_and_nothing_found_to_be_no() {
    assert_eq!(installed(&[Some(false), Some(true)]), Installed::Yes);
    assert_eq!(installed(&[None, Some(true)]), Installed::Yes);
    assert_eq!(installed(&[Some(false), Some(false)]), Installed::No);
    assert_eq!(installed(&[Some(false), None]), Installed::Unknown);
    assert_eq!(installed(&[]), Installed::Unknown);
    // Every runtime doze can name has something to look for on each system; the rest have nothing, so are never
    // "not installed".
    for os in [Os::Mac, Os::Linux] {
        for holder in HOLDERS {
            let named = !matches!(holder, Holder::None | Holder::Doze | Holder::Unknown);
            assert_eq!(!evidence(holder, os).is_empty(), named, "{holder:?} {os:?}");
        }
    }
    assert!(
        evidence(Holder::DockerDesktop, Os::Mac)
            .contains(&Evidence::System("/Applications/Docker.app"))
    );
    assert!(evidence(Holder::Colima, Os::Mac).contains(&Evidence::Command("colima")));
}

/// Board cli-13 (the dry run) and docker-05 (the take).
#[test]
fn the_dry_run_and_the_take_say_where_it_points_and_how_to_undo() {
    let ours = "/Users/you/.doze/containers/run/docker.sock";
    let home = Some("/Users/you");
    assert_eq!(
        plain(&DefaultDid::WouldTake { leftover: None }.lines(DEFAULT_SOCKET, ours, home, &DZC)),
        [
            "would point /var/run/docker.sock at ~/.doze/containers/run/docker.sock (one password)",
            "undo: dzc default --undo",
        ]
    );
    assert_eq!(
        plain(&DefaultDid::Took { leftover: None }.lines(DEFAULT_SOCKET, ours, home, &DZC)),
        [
            "✓  /var/run/docker.sock → ~/.doze/containers/run/docker.sock",
            "undo: dzc default --undo",
        ]
    );
    assert_eq!(
        plain(&DefaultDid::GaveBack { was: None }.lines(DEFAULT_SOCKET, ours, home, &DZC)),
        ["✓  /var/run/docker.sock: removed the link (nothing was there before)"]
    );
    assert_eq!(DefaultDid::WouldGiveBack.word(), "give-back");
}

/// A leftover is taken, and said: before (the dry run) and after.
#[test]
fn a_leftover_link_is_said_before_and_after_it_is_taken() {
    let ours = "/Users/you/.doze/containers/run/docker.sock";
    let leftover = Some(Holder::DockerDesktop);
    assert_eq!(
        plain(&DefaultDid::WouldTake { leftover }.lines(DEFAULT_SOCKET, ours, None, &DZC)),
        [
            "would point /var/run/docker.sock at /Users/you/.doze/containers/run/docker.sock (one password)",
            "the link was left behind by Docker Desktop, which is no longer installed",
            "undo: dzc default --undo",
        ]
    );
    let took = plain(&DefaultDid::Took { leftover }.lines(DEFAULT_SOCKET, ours, None, &DZC));
    assert_eq!(
        took[1],
        "the link was left behind by Docker Desktop, which is no longer installed"
    );
    assert_eq!(
        (
            DefaultDid::Took { leftover }.word(),
            DefaultDid::WouldTake { leftover }.word()
        ),
        ("took", "take")
    );
    let back = DefaultDid::GaveBack {
        was: Some("/Users/me/.docker/run/docker.sock".into()),
    };
    assert_eq!(
        plain(&back.lines(DEFAULT_SOCKET, ours, None, &DZC)),
        ["✓  /var/run/docker.sock: points at /Users/me/.docker/run/docker.sock again"]
    );
}

/// A runtime that answers is refused with what really stops it claiming the socket: quitting it leaves its link.
#[test]
fn a_running_holder_is_named_with_the_real_remedy() {
    let p = held(
        &socket(Holder::DockerDesktop, true, true),
        Refusal::Live,
        &DZC,
    );
    assert_eq!(p.code.exit, 10);
    assert_eq!(
        p.message,
        "/var/run/docker.sock belongs to Docker Desktop, which is running"
    );
    assert_eq!(
        p.notes,
        ["taking it would break Docker Desktop for every tool that uses it"]
    );
    assert_eq!(
        p.fix.as_deref(),
        Some(
            "turn off Docker Desktop's Settings › Advanced › \"Allow the default Docker socket to be used\"\nor use this shell only: eval \"$(dzc shell-init)\""
        )
    );
    assert!(!p.fix.unwrap().contains("quit"));
    let engine = held(
        &socket(Holder::DockerEngine, false, true),
        Refusal::Live,
        &Invocation::DOZE,
    );
    assert_eq!(
        engine.fix.as_deref(),
        Some(
            "sudo systemctl disable --now docker.socket\nor use this shell only: eval \"$(doze containers shell-init)\""
        )
    );
    assert_eq!(
        remedy(Holder::OrbStack),
        "stop OrbStack from claiming the socket"
    );
    assert_eq!(
        remedy(Holder::Unknown),
        "stop the program that made it from claiming the socket"
    );
}

/// A holder that is not running but installed is still left alone, with the same remedy; a path of unknown
/// origin is never guessed at.
#[test]
fn a_holder_that_would_come_back_and_a_path_of_unknown_origin_are_left_alone() {
    let p = held(
        &socket(Holder::DockerDesktop, true, false),
        Refusal::WouldComeBack,
        &Invocation::DOZE,
    );
    assert_eq!(
        p.message,
        "/var/run/docker.sock belongs to Docker Desktop (a link to /Users/me/.docker/run/docker.sock)"
    );
    assert!(p.notes[0].contains("the two would take turns"));
    assert!(
        p.fix
            .as_deref()
            .unwrap()
            .starts_with("turn off Docker Desktop's Settings")
    );
    assert!(
        p.fix
            .as_deref()
            .unwrap()
            .ends_with("or use this shell only: eval \"$(doze containers shell-init)\"")
    );
    let u = held(
        &socket(Holder::Unknown, false, false),
        Refusal::UnknownOrigin,
        &DZC,
    );
    assert_eq!(
        u.message,
        "/var/run/docker.sock belongs to a program doze cannot name"
    );
    assert_eq!(
        u.fix.as_deref(),
        Some(
            "stop the program that made it, or remove it yourself once you are sure nothing uses it\nor use this shell only: eval \"$(dzc shell-init)\""
        )
    );
    let gone = nothing_to_give_back(DEFAULT_SOCKET, &DZC);
    assert_eq!(
        gone.fix.as_deref(),
        Some("dzc status   (says who holds it now)")
    );
    let unit = unit_holds("/etc/systemd/system/docker.socket", DEFAULT_SOCKET, &DZC);
    assert!(
        unit.fix
            .unwrap()
            .starts_with("sudo systemctl disable --now docker.socket\n")
    );
}

/// The app's question says the terminal already talks to Doze only when it does (the audit found it said so while
/// the same page said docker was not pointed here).
#[test]
fn the_sheet_says_the_terminal_talks_to_doze_only_when_it_does() {
    for p in [Pointed::Shell, Pointed::Context] {
        assert!(sheet_sentence(p).starts_with("Your terminal already talks to Doze."));
    }
    for p in [Pointed::No, Pointed::DefaultSocket] {
        assert!(
            !sheet_sentence(p).contains("already talks to Doze"),
            "{p:?}"
        );
    }
    assert!(sheet_sentence(Pointed::No).contains("the shell line does"));
}
