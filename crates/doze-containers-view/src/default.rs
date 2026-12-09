//! Becoming the machine's default Docker socket (`default`, `default --undo`): what is said before, after, and when
//! it is refused. The socket is taken only when it is free or a leftover: it never wrestles another runtime for it.
//!
//! What is done is a table over three facts ([`decide`]): who the path names ([`Holder`], by where a link points),
//! whether something answers on it, and whether that runtime is still installed ([`installed`]).
//!
//! | the default socket is | do |
//! |---|---|
//! | absent | take |
//! | ours | nothing: it already points at this engine |
//! | another runtime's, something answers | refuse, naming what stops that runtime claiming it |
//! | another runtime's link, nothing answers, the runtime installed (or not known) | refuse: it would put it back |
//! | another runtime's link, nothing answers, the runtime not installed | take the leftover, recording the link |
//! | a real socket file, or a link of unknown origin, nothing answers | refuse: never guess |
//!
//! There is no force: a socket is never taken from an installed runtime.

use crate::docker::{DefaultSocket, Holder, Pointed};
use crate::format::tilde;
use crate::invocation::{Invocation, Os};
use crate::problem::{Problem, codes};
use crate::text::{Line, Mark};

/// What `default` did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefaultDid {
    /// It already points at this engine.
    AlreadyOurs,
    /// It would be pointed here (`--dry-run`); `leftover` is the runtime whose dead link is there, if one is.
    WouldTake {
        /// The runtime, no longer installed, that left its link behind.
        leftover: Option<Holder>,
    },
    /// It was pointed here.
    Took {
        /// The runtime, no longer installed, that left its link behind.
        leftover: Option<Holder>,
    },
    /// It would be given back (`--undo --dry-run`).
    WouldGiveBack,
    /// It was given back; `was` is the link that was there before, if one was.
    GaveBack {
        /// What the path pointed at before doze took it.
        was: Option<String>,
    },
}

impl DefaultDid {
    /// The word in the document's `did`.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            DefaultDid::AlreadyOurs => "none",
            DefaultDid::WouldTake { .. } => "take",
            DefaultDid::Took { .. } => "took",
            DefaultDid::WouldGiveBack => "give-back",
            DefaultDid::GaveBack { .. } => "gave-back",
        }
    }

    /// The lines a person reads: `socket` is the default socket, `ours` this engine's, `home` the person's.
    #[must_use]
    pub fn lines(
        &self,
        socket: &str,
        ours: &str,
        home: Option<&str>,
        inv: &Invocation,
    ) -> Vec<Line> {
        let ours = tilde(ours, home);
        let undo = || Line::of("undo: ").cool(inv.cmd("default --undo"));
        let left = |leftover: &Option<Holder>| {
            leftover.map(|h| {
                Line::new().dim(format!(
                    "the link was left behind by {}, which is no longer installed",
                    h.name()
                ))
            })
        };
        match self {
            DefaultDid::AlreadyOurs => vec![
                Mark::TICK
                    .line()
                    .text(format!("  {socket} already points at this engine")),
            ],
            DefaultDid::WouldTake { leftover } => {
                let mut out = vec![
                    Line::of(format!("would point {socket} at {ours}")).dim(" (one password)"),
                ];
                out.extend(left(leftover));
                out.push(undo());
                out
            }
            DefaultDid::Took { leftover } => {
                let mut out = vec![Mark::TICK.line().text(format!("  {socket} → {ours}"))];
                out.extend(left(leftover));
                out.push(undo());
                out
            }
            DefaultDid::WouldGiveBack => {
                vec![Line::of(format!("would give {socket} back as it was")).dim(" (one password)")]
            }
            DefaultDid::GaveBack { was: None } => vec![Mark::TICK.line().text(format!(
                "  {socket}: removed the link (nothing was there before)"
            ))],
            DefaultDid::GaveBack { was: Some(old) } => vec![
                Mark::TICK
                    .line()
                    .text(format!("  {socket}: points at {old} again")),
            ],
        }
    }
}

/// Whether a runtime is still installed on this machine, from what was looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    /// Something of it was found.
    Yes,
    /// Everything that would be there was looked for and none of it is.
    No,
    /// It could not be told (nothing is known to look for, or a place could not be looked at). Treated as
    /// installed: when unsure, refuse.
    Unknown,
}

/// One thing whose presence means a runtime is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// A file or folder of the system (`/Applications/Docker.app`, a systemd unit).
    System(&'static str),
    /// A file or folder under the person's home (`Applications/Docker.app`, `.colima`).
    Home(&'static str),
    /// A program on the PATH (`colima`).
    Command(&'static str),
}

/// What to look for to tell whether `holder` is installed. Empty for a holder that is not a runtime doze can name.
#[must_use]
pub fn evidence(holder: Holder, os: Os) -> &'static [Evidence] {
    use Evidence::{Command, Home, System};
    match (holder, os) {
        (Holder::DockerDesktop, Os::Mac) => &[
            System("/Applications/Docker.app"),
            Home("Applications/Docker.app"),
        ],
        (Holder::DockerDesktop, Os::Linux) => &[
            System("/opt/docker-desktop"),
            System("/usr/lib/systemd/user/docker-desktop.service"),
            Command("docker-desktop"),
        ],
        (Holder::OrbStack, _) => &[
            System("/Applications/OrbStack.app"),
            Home("Applications/OrbStack.app"),
            Command("orbctl"),
        ],
        (Holder::Colima, _) => &[Command("colima"), Home(".colima")],
        (Holder::RancherDesktop, Os::Mac) => &[
            System("/Applications/Rancher Desktop.app"),
            Home("Applications/Rancher Desktop.app"),
            Command("rdctl"),
        ],
        (Holder::RancherDesktop, Os::Linux) => &[System("/opt/rancher-desktop"), Command("rdctl")],
        (Holder::Podman, _) => &[
            Command("podman"),
            System("/Applications/Podman Desktop.app"),
        ],
        (Holder::Lima, _) => &[Command("limactl"), Home(".lima")],
        (Holder::DockerEngine, _) => &[
            System("/etc/systemd/system/docker.socket"),
            System("/usr/lib/systemd/system/docker.socket"),
            System("/lib/systemd/system/docker.socket"),
            System("/usr/lib/systemd/system/docker.service"),
            System("/lib/systemd/system/docker.service"),
            Command("dockerd"),
        ],
        (Holder::None | Holder::Doze | Holder::Unknown, _) => &[],
    }
}

/// Whether a runtime is installed, from what was found of its [`evidence`], in order: `Some(true)` found,
/// `Some(false)` looked for and not there, `None` could not be looked at (no home, no PATH). Anything found
/// means installed; only a full list of things not there means not installed.
#[must_use]
pub fn installed(found: &[Option<bool>]) -> Installed {
    if found.contains(&Some(true)) {
        Installed::Yes
    } else if found.is_empty() || found.contains(&None) {
        Installed::Unknown
    } else {
        Installed::No
    }
}

/// Why the default socket is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Something answers on it: a runtime is using it now.
    Live,
    /// Nothing answers, but the runtime it links to is installed (or cannot be told not to be): it would put the
    /// link back when it starts, and the two would take turns.
    WouldComeBack,
    /// A real socket file, or a link doze cannot name the maker of, that nothing answers on: never guessed at.
    UnknownOrigin,
}

/// What `default` does about the default socket as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Point it here. `leftover` is the runtime whose dead link is replaced (and recorded, so `--undo` puts it
    /// back exactly).
    Take {
        /// The runtime that left the link behind, when the path is not empty.
        leftover: Option<Holder>,
    },
    /// Nothing: it already points at this engine.
    AlreadyOurs,
    /// Leave it as it is.
    Refuse(Refusal),
}

/// The table: what to do, from who the path names, whether it is a link, whether something answers, and whether
/// that runtime is installed. Deciding twice from the same facts decides the same.
#[must_use]
pub fn decide(s: &DefaultSocket, installed: Installed) -> Decision {
    match s.holder {
        Holder::None => Decision::Take { leftover: None },
        Holder::Doze => Decision::AlreadyOurs,
        _ if s.live => Decision::Refuse(Refusal::Live),
        Holder::Unknown => Decision::Refuse(Refusal::UnknownOrigin),
        // A real socket file names no one by where it points: its maker is a guess.
        _ if s.target.is_none() => Decision::Refuse(Refusal::UnknownOrigin),
        holder => match installed {
            Installed::No => Decision::Take {
                leftover: Some(holder),
            },
            Installed::Yes | Installed::Unknown => Decision::Refuse(Refusal::WouldComeBack),
        },
    }
}

/// What stops a runtime claiming the default socket: the real remedy (quitting it leaves its link, and the next
/// try is refused again).
#[must_use]
pub fn remedy(holder: Holder) -> String {
    match holder {
        Holder::DockerDesktop => "turn off Docker Desktop's Settings › Advanced › \"Allow the default Docker socket to be used\"".to_owned(),
        Holder::DockerEngine => "sudo systemctl disable --now docker.socket".to_owned(),
        Holder::Unknown => "stop the program that made it from claiming the socket".to_owned(),
        h => format!("stop {} from claiming the socket", h.name()),
    }
}

/// The default socket is left as it is: refused, named, nothing changed, the remedy and the shell way offered.
#[must_use]
pub fn held(s: &DefaultSocket, why: Refusal, inv: &Invocation) -> Problem {
    let name = s.holder.name();
    let shell = format!(
        "or use this shell only: eval \"$({})\"",
        inv.cmd("shell-init")
    );
    let link = s
        .target
        .as_ref()
        .map(|t| format!(" (a link to {t})"))
        .unwrap_or_default();
    match why {
        Refusal::Live => Problem::new(
            codes::SOCKET_HELD,
            format!("{} belongs to {name}, which is running", s.path),
        )
        .note(format!(
            "taking it would break {name} for every tool that uses it"
        ))
        .fix(format!("{}\n{shell}", remedy(s.holder))),
        Refusal::WouldComeBack => Problem::new(
            codes::SOCKET_HELD,
            format!("{} belongs to {name}{link}", s.path),
        )
        .note(format!(
            "nothing answers on it now, but {name} would put it back when it starts, and the two would take turns"
        ))
        .fix(format!("{}\n{shell}", remedy(s.holder))),
        Refusal::UnknownOrigin => Problem::new(
            codes::SOCKET_HELD,
            format!("{} belongs to {name}{link}", s.path),
        )
        .note("nothing answers on it now, and doze cannot tell what made it")
        .fix(format!(
            "stop the program that made it, or remove it yourself once you are sure nothing uses it\n{shell}"
        )),
    }
}

/// On Linux a `docker.socket` unit means a Docker Engine owns the default socket, running or not.
#[must_use]
pub fn unit_holds(unit: &str, socket: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::SOCKET_HELD,
        format!("{socket} belongs to Docker Engine: its socket unit ({unit}) owns it"),
    )
    .fix(format!(
        "{}\nor use this shell only: eval \"$({})\"",
        remedy(Holder::DockerEngine),
        inv.cmd("shell-init")
    ))
}

/// `--undo` with no record of a take.
#[must_use]
pub fn nothing_to_give_back(socket: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::NOTHING_TO_DO,
        format!("doze has no record of taking {socket}: nothing to give back"),
    )
    .fix(format!("{}   (says who holds it now)", inv.cmd("status")))
}

/// `--undo` when the path no longer points at this engine.
#[must_use]
pub fn no_longer_ours(now: &DefaultSocket, record: &str) -> Problem {
    let found = now.target.as_ref().map_or_else(
        || now.holder.name().to_owned(),
        |t| format!("it points at {t}"),
    );
    Problem::new(
        codes::SOCKET_HELD,
        format!(
            "{} no longer points at Doze ({found}): doze leaves it as it is",
            now.path
        ),
    )
    .note(format!(
        "the record of what was there before stays in {record}"
    ))
}

/// The first sentence of the app's question "Use Doze for every Docker tool?" (storyboard app-14), true to where
/// `docker` points now: it says the terminal already talks to Doze only when it does.
#[must_use]
pub fn sheet_sentence(pointed: Pointed) -> &'static str {
    match pointed {
        Pointed::Shell | Pointed::Context => {
            "Your terminal already talks to Doze. Some tools (IDEs, Testcontainers, scripts) ignore that and look \
             for Docker at one fixed place. Doze can answer there too."
        }
        Pointed::DefaultSocket => "Every Docker tool already finds Doze at the fixed place.",
        Pointed::No => {
            "Some tools (IDEs, Testcontainers, scripts) look for Docker at one fixed place, whatever your terminal \
             uses. Doze can answer there. This does not point your terminal's docker here: the shell line does."
        }
    }
}

#[cfg(test)]
#[path = "default_tests.rs"]
mod tests;
