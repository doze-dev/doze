//! The plans over every starting state, carried out on a model of the machine that fails as the real one does (a
//! bootstrap of a loaded job, a link onto a taken name).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use doze_containers_client::launchd::{Job, agent_file};

use super::*;

const USER: &str = "/Users/me";
const UID: u32 = 501;

fn job() -> Job {
    Job::engine(
        Path::new("/Users/me/.doze"),
        Path::new(USER),
        Path::new("/var/folders/x/T"),
        Path::new("/Users/me/.doze/containers/engine/0.3.0-abcdef012345"),
    )
}

fn states() -> Vec<Machine> {
    let mut all = Vec::new();
    for file in [File::Absent, File::Same, File::Different] {
        for loaded in [false, true] {
            for (run_dir, docker_link) in [
                (false, Link::Absent),
                (true, Link::Absent),
                (true, Link::Right),
                (true, Link::Other),
            ] {
                // launchd makes the socket of a loaded job (someone may have removed it since), and leaves it behind
                // at bootout; there is none without its folder.
                for socket in [false, true] {
                    if !run_dir && socket {
                        continue;
                    }
                    all.push(Machine {
                        file,
                        loaded,
                        run_dir,
                        docker_link,
                        socket,
                    });
                }
            }
        }
    }
    all
}

/// The machine after `steps`, failing where the real one would.
// WHY: the model of the machine is one match over every step, read top to bottom.
#[allow(clippy::cognitive_complexity)]
fn carried_out(mut machine: Machine, steps: &[Step], job: &Job) -> Machine {
    let plist = agent_file(Path::new(USER), &job.label);
    for step in steps {
        let at = format!("`{step}` on {machine:?}");
        match step {
            Step::MakeDir(path) => {
                assert_eq!(*path, job.run_dir(), "{at}");
                machine.run_dir = true;
            }
            Step::WriteFile { path, contents } => {
                assert_eq!(*path, plist, "{at}");
                assert!(
                    !machine.loaded,
                    "{at}: launchd would keep the old definition"
                );
                machine.file = if *contents == job.plist() {
                    File::Same
                } else {
                    File::Different
                };
            }
            Step::Bootout { target } => {
                assert_eq!(target, "gui/501/dev.doze.containers", "{at}");
                assert!(
                    machine.loaded,
                    "{at}: bootout of a job that is not loaded fails"
                );
                machine.loaded = false;
            }
            Step::Bootstrap {
                domain,
                plist: file,
                socket,
            } => {
                assert_eq!(*socket, job.socket, "{at}");
                assert!(
                    !machine.socket,
                    "{at}: a bootstrap onto a taken socket path fails"
                );
                assert_eq!((domain.as_str(), file), ("gui/501", &plist), "{at}");
                assert!(!machine.loaded, "{at}: bootstrap of a loaded job fails");
                assert_eq!(
                    machine.file,
                    File::Same,
                    "{at}: the file launchd reads is the one wanted"
                );
                assert!(
                    machine.run_dir,
                    "{at}: launchd does not make the socket's directory"
                );
                machine.loaded = true;
                machine.socket = true;
            }
            Step::Link { link, target } => {
                assert_eq!(
                    (link, target.as_str()),
                    (&job.docker_link(), "engine.sock"),
                    "{at}"
                );
                assert!(machine.run_dir, "{at}: no directory to link in");
                assert_eq!(machine.docker_link, Link::Absent, "{at}: the name is taken");
                machine.docker_link = Link::Right;
            }
            Step::Remove(path) => removed(&mut machine, path, job, &plist, &at),
        }
    }
    machine
}

/// A `rm` on the model: of the job's file, its socket or the Docker link.
fn removed(machine: &mut Machine, path: &Path, job: &Job, plist: &Path, at: &str) {
    if path == plist {
        assert_ne!(machine.file, File::Absent, "{at}: nothing to remove");
        assert!(!machine.loaded, "{at}: the job is still loaded");
        machine.file = File::Absent;
    } else if path == job.socket {
        assert!(machine.socket, "{at}: nothing to remove");
        assert!(!machine.loaded, "{at}: launchd still holds it");
        machine.socket = false;
    } else {
        assert_eq!(*path, job.docker_link(), "{at}");
        assert_ne!(machine.docker_link, Link::Absent, "{at}: nothing to remove");
        machine.docker_link = Link::Absent;
    }
}

fn kinds(steps: &[Step]) -> Vec<&'static str> {
    steps
        .iter()
        .map(|step| match step {
            Step::MakeDir(_) => "mkdir",
            Step::WriteFile { .. } => "write",
            Step::Bootout { .. } => "bootout",
            Step::Bootstrap { .. } => "bootstrap",
            Step::Link { .. } => "link",
            Step::Remove(_) => "rm",
        })
        .collect()
}

/// The table, by the job's file and whether launchd has it, on a machine whose run directory and Docker link
/// are in place.
#[test]
fn install_by_the_file_and_whether_it_is_loaded() {
    let table: [(File, bool, &[&str]); 6] = [
        (File::Absent, false, &["write", "bootstrap"]),
        (File::Absent, true, &["bootout", "write", "rm", "bootstrap"]),
        (File::Same, false, &["bootstrap"]),
        (File::Same, true, &[]),
        (File::Different, false, &["write", "bootstrap"]),
        (
            File::Different,
            true,
            &["bootout", "write", "rm", "bootstrap"],
        ),
    ];
    for (file, loaded, expected) in table {
        let machine = Machine {
            file,
            loaded,
            run_dir: true,
            docker_link: Link::Right,
            socket: loaded,
        };
        let steps = install(&job(), UID, Path::new(USER), machine);
        assert_eq!(kinds(&steps), expected, "{machine:?}");
    }
}

/// The same for the run directory and the Docker socket's name, on a machine whose job is in place: they are put
/// right without touching launchd.
#[test]
fn install_by_the_run_directory_and_the_docker_link() {
    let table: [(bool, Link, &[&str]); 4] = [
        (
            false,
            Link::Absent,
            &["bootout", "mkdir", "link", "bootstrap"],
        ),
        (true, Link::Absent, &["link"]),
        (true, Link::Right, &[]),
        (true, Link::Other, &["rm", "link"]),
    ];
    for (run_dir, docker_link, expected) in table {
        let machine = Machine {
            file: File::Same,
            loaded: true,
            run_dir,
            docker_link,
            socket: run_dir,
        };
        let steps = install(&job(), UID, Path::new(USER), machine);
        assert_eq!(kinds(&steps), expected, "{machine:?}");
    }
}

#[test]
fn remove_by_the_file_and_whether_it_is_loaded() {
    let table: [(File, bool, Link, &[&str]); 7] = [
        (File::Absent, false, Link::Absent, &[]),
        (File::Absent, true, Link::Absent, &["bootout", "rm"]),
        (File::Same, false, Link::Absent, &["rm"]),
        (
            File::Same,
            true,
            Link::Right,
            &["bootout", "rm", "rm", "rm"],
        ),
        (File::Different, false, Link::Right, &["rm", "rm"]),
        (
            File::Different,
            true,
            Link::Absent,
            &["bootout", "rm", "rm"],
        ),
        // A Docker socket that is not our link is somebody else's: left alone.
        (File::Absent, false, Link::Other, &[]),
    ];
    for (file, loaded, docker_link, expected) in table {
        let machine = Machine {
            file,
            loaded,
            run_dir: true,
            docker_link,
            socket: loaded,
        };
        let steps = remove(&job(), UID, Path::new(USER), machine);
        assert_eq!(kinds(&steps), expected, "{machine:?}");
    }
}

/// Every starting state (42): the install plan can be carried out step by step, ends with the job in place, and
/// asked again has nothing to do. Likewise the removal.
#[test]
fn from_every_state_a_plan_carried_out_ends_settled_and_is_then_empty() {
    let (job, user) = (job(), Path::new(USER));
    let all = states();
    assert_eq!(all.len(), 42);
    for start in all {
        let after = carried_out(start, &install(&job, UID, user, start), &job);
        let installed = Machine {
            file: File::Same,
            loaded: true,
            run_dir: true,
            docker_link: Link::Right,
            socket: true,
        };
        assert_eq!(after, installed, "installed from {start:?}");
        assert_eq!(
            install(&job, UID, user, after),
            [],
            "install twice from {start:?}"
        );

        let gone = carried_out(start, &remove(&job, UID, user, start), &job);
        assert_eq!(
            (gone.file, gone.loaded),
            (File::Absent, false),
            "removed from {start:?}"
        );
        assert_ne!(
            gone.docker_link,
            Link::Right,
            "our link goes: from {start:?}"
        );
        assert_eq!(
            gone.run_dir, start.run_dir,
            "the run directory is not the removal's"
        );
        assert_eq!(
            remove(&job, UID, user, gone),
            [],
            "remove twice from {start:?}"
        );

        // And one after the other, either way round.
        let back = carried_out(after, &remove(&job, UID, user, after), &job);
        assert_eq!(
            remove(&job, UID, user, back),
            [],
            "install then remove from {start:?}"
        );
        let again = carried_out(gone, &install(&job, UID, user, gone), &job);
        assert_eq!(again, installed, "remove then install from {start:?}");
    }
}

/// A plan reads as the lines a person would type.
#[test]
fn a_plan_reads_as_command_lines() {
    let nothing = Machine {
        file: File::Absent,
        loaded: false,
        run_dir: false,
        docker_link: Link::Absent,
        socket: false,
    };
    let lines: Vec<String> = install(&job(), UID, Path::new(USER), nothing)
        .iter()
        .map(ToString::to_string)
        .collect();
    let bytes = job().plist().len();
    assert_eq!(
        lines,
        [
            "mkdir -p /Users/me/.doze/containers/run".to_owned(),
            "ln -s engine.sock /Users/me/.doze/containers/run/docker.sock".to_owned(),
            format!(
                "write /Users/me/Library/LaunchAgents/dev.doze.containers.plist ({bytes} bytes)"
            ),
            "launchctl bootstrap gui/501 /Users/me/Library/LaunchAgents/dev.doze.containers.plist"
                .to_owned(),
        ]
    );
    let everything = Machine {
        file: File::Same,
        loaded: true,
        run_dir: true,
        docker_link: Link::Right,
        socket: true,
    };
    let lines: Vec<String> = remove(&job(), UID, Path::new(USER), everything)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        lines,
        [
            "launchctl bootout gui/501/dev.doze.containers",
            "rm /Users/me/Library/LaunchAgents/dev.doze.containers.plist",
            "rm /Users/me/.doze/containers/run/docker.sock",
            "rm /Users/me/.doze/containers/run/engine.sock",
        ]
    );
}
