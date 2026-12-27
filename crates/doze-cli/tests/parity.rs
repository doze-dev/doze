//! The verb table (`doze_control::actions`) and the command surface agree both ways (Go `TestActionRegistryParity`):
//! every verb meant for the CLI is a command (by its name; its aliases are the command's too), and every command that
//! acts on a stack is in the table. Adding a verb to one side only fails here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use clap::CommandFactory;
use doze_cli::cli::Cli;
use doze_control::actions;
use std::collections::BTreeSet;

/// Commands that are faces or plumbing, not verbs on a stack.
const META: &[&str] = &[
    "open",
    "modules",
    "version",
    "dns-setup",
    "completion",
    "help",
    "update",
    "bug",
    "uninstall",
    // The containers engine's noun group: its verbs are held to the engine's ops by `engine_ops` below.
    "containers",
];

#[test]
fn every_verb_is_a_command_and_every_command_a_verb() {
    let root = Cli::command();
    let mut names = BTreeSet::new();
    for c in root.get_subcommands() {
        names.insert(c.get_name().to_owned());
        for a in c.get_all_aliases() {
            names.insert(a.to_owned());
        }
    }
    for a in actions::ALL.iter().filter(|a| a.cli) {
        assert!(names.contains(a.name), "verb {:?} has no command", a.name);
        let cmd = root.find_subcommand(a.name).unwrap();
        for alias in a.aliases {
            // `sync`'s `apply` is the daemon's op name, not a spelling people type.
            if *alias == "apply" {
                continue;
            }
            assert!(
                cmd.get_all_aliases().any(|x| x == *alias),
                "{:?} has no alias {alias:?}",
                a.name
            );
        }
    }
    for c in root.get_subcommands() {
        if c.is_hide_set() || META.contains(&c.get_name()) {
            continue;
        }
        assert!(
            actions::lookup(c.get_name()).is_some(),
            "command {:?} is not in the verb table",
            c.get_name()
        );
    }
}

/// The engine's control ops (control protocol 1, `doze-containers-client`) and the commands: every op a person can
/// trigger from the app has a `doze containers` command (DESIGN §1, principle 1). The match has no wildcard, so an op
/// added to the protocol does not compile here until it is given a command or a reason it has none.
#[cfg(unix)]
mod engine_ops {
    use super::*;
    use doze_containers_client::StreamTicket;
    use doze_containers_client::control::{Create, Exec, Op, Sleep};

    fn command_for(op: &Op) -> Result<&'static [&'static str], &'static str> {
        match op {
            Op::EngineStatus => Ok(&["containers status"]),
            Op::EngineWake => Ok(&["containers wake", "containers engine start"]),
            Op::EngineStop { .. } => Ok(&["containers engine stop", "containers sleep"]),
            Op::Events { .. } => Ok(&["containers status"]),
            Op::ContainerList => Ok(&["containers", "containers names"]),
            Op::DiskUsage => Ok(&["containers disk"]),
            Op::DiskReclaim { .. } => Ok(&["containers clean"]),
            Op::EngineWarm { .. } => Ok(&["containers engine warm", "containers settings"]),
            Op::EngineSettings | Op::EngineConfigure(_) => Ok(&["containers settings"]),
            Op::ContainerSleep { .. } => {
                Err("the stack daemon's own: it decides when a stack's container sleeps")
            }
            Op::ContainerReady { .. } => {
                Err("the stack daemon's own: it waits for a container it starts to be ready")
            }
            Op::Stats { .. } => Err("read by the live view (`top`, track C1); not a verb"),
            Op::Cancel { .. } | Op::StreamResize { .. } => Err("protocol plumbing"),
            Op::ImagePull { .. } => Ok(&["containers pull", "containers run"]),
            Op::ImageList => Ok(&["containers images"]),
            Op::ContainerCreate(_) | Op::ContainerAttach { .. } => Ok(&["containers run"]),
            Op::ContainerStart { .. } => Ok(&["containers start", "containers restart"]),
            Op::ContainerStop { .. } => Ok(&["containers stop", "containers restart"]),
            Op::ContainerSignal { .. } => Err("Ctrl-C during `containers run`; no verb of its own"),
            Op::ContainerRemove { .. } => Ok(&["containers rm"]),
            Op::ContainerInspect { .. } => Ok(&["containers inspect"]),
            Op::ContainerLogs { .. } => Ok(&["containers logs"]),
            Op::ContainerExec(_) => Ok(&["containers exec"]),
            Op::ContainerFiles { .. } | Op::ContainerRead { .. } => Err(
                "the app's Files tab browses them; in a terminal `containers exec` lists and reads, `docker cp` copies out",
            ),
            Op::VolumeCreate { .. } => Ok(&["containers volume create"]),
            Op::VolumeList => Ok(&["containers volume ls"]),
            Op::VolumeRemove { .. } => Ok(&["containers volume rm"]),
            Op::ImageRemove { .. } => {
                Err("images beyond pull and clean stay Docker's (`docker rmi`)")
            }
        }
    }

    #[allow(clippy::too_many_lines)] // WHY: one line per op of the protocol, kept as one list
    fn every_op() -> Vec<Op> {
        let c = || "c".to_owned();
        vec![
            Op::Cancel { target: 1 },
            Op::EngineStatus,
            Op::EngineWake,
            Op::EngineStop {
                force: false,
                exit: false,
            },
            Op::EngineWarm { secs: Some(300) },
            Op::EngineSettings,
            Op::EngineConfigure(Box::default()),
            Op::Stats { interval_ms: None },
            Op::Events {
                since: None,
                stock: false,
            },
            Op::ImagePull {
                reference: c(),
                platform: None,
            },
            Op::ImageList,
            Op::ImageRemove { image: c() },
            Op::ContainerCreate(Box::new(Create {
                name: None,
                image: c(),
                request: Default::default(),
                sleep: Sleep::Default,
                stack: None,
                auto_remove: false,
            })),
            Op::ContainerStart { container: c() },
            Op::ContainerStop {
                container: c(),
                grace_secs: None,
            },
            Op::ContainerSleep {
                container: c(),
                if_unused: false,
            },
            Op::ContainerReady {
                container: c(),
                by: None,
            },
            Op::ContainerSignal {
                container: c(),
                signal: c(),
            },
            Op::ContainerRemove {
                container: c(),
                force: false,
                volumes: false,
            },
            Op::ContainerList,
            Op::ContainerInspect { container: c() },
            Op::ContainerLogs {
                container: c(),
                follow: false,
                tail: None,
                timestamps: false,
            },
            Op::ContainerExec(Box::new(Exec {
                container: c(),
                argv: vec![],
                env: vec![],
                user: None,
                working_dir: None,
                tty: false,
            })),
            Op::ContainerAttach { container: c() },
            Op::ContainerFiles {
                container: c(),
                path: "/".to_owned(),
                most: None,
                wake: false,
            },
            Op::ContainerRead {
                container: c(),
                path: "/".to_owned(),
                offset: 0,
                length: 1,
                wake: false,
            },
            Op::StreamResize {
                stream: StreamTicket(c()),
                cols: 80,
                rows: 24,
            },
            Op::VolumeCreate {
                name: c(),
                labels: Default::default(),
            },
            Op::VolumeList,
            Op::VolumeRemove { name: c() },
            Op::DiskUsage,
            Op::DiskReclaim {
                dry_run: false,
                volumes: false,
            },
        ]
    }

    #[test]
    fn every_engine_op_a_person_triggers_is_a_command() {
        let root = Cli::command();
        let mut verbs = BTreeSet::new();
        for op in every_op() {
            let Ok(commands) = command_for(&op) else {
                continue;
            };
            for line in commands {
                let mut cmd = &root;
                for word in line.split(' ') {
                    cmd = cmd
                        .find_subcommand(word)
                        .unwrap_or_else(|| panic!("{op:?}: `doze {line}` is not a command"));
                }
                verbs.insert(*line);
            }
        }
        // And back: every `doze containers` verb is one of those, or says what it is instead.
        let extra = [
            "doctor",
            // `ps` is the list by its Docker name; `engine` is a group, whose words are checked above.
            "ps",
            "engine",
            // Another group; its `cp` reads through Docker's socket.
            "volume",
            "env",
            "shell-init",
            "default",
            "context",
            "install",
            "uninstall",
            // The live view (doze-containers-tui) reads `stats` and `events`; its keys ask for the verbs above.
            "top",
            // A container by its .doze name in the browser: reads `container.list`, which every list does.
            "open",
            // Of a container that projects share: the daemon that runs it does these, not the engine.
            "off",
            "on",
            "reset",
        ];
        let containers = root.find_subcommand("containers").unwrap();
        for sub in containers.get_subcommands() {
            let line = format!("containers {}", sub.get_name());
            assert!(
                verbs.contains(line.as_str()) || extra.contains(&sub.get_name()),
                "`doze {line}` triggers no engine op and is not listed as a local command"
            );
        }
    }
}
