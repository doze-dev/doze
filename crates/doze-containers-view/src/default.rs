//! Becoming the machine's default Docker socket (`default`, `default --undo`): what is said before, after, and when
//! it is refused. The socket is taken only when it is free; it never wrestles another runtime for it.

use crate::docker::{DefaultSocket, Holder};
use crate::format::tilde;
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::text::{Line, Mark};

/// What `default` did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefaultDid {
    /// It already points at this engine.
    AlreadyOurs,
    /// It would be pointed here (`--dry-run`).
    WouldTake,
    /// It was pointed here.
    Took,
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
            DefaultDid::WouldTake => "take",
            DefaultDid::Took => "took",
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
        match self {
            DefaultDid::AlreadyOurs => vec![
                Mark::TICK
                    .line()
                    .text(format!("  {socket} already points at this engine")),
            ],
            DefaultDid::WouldTake => vec![
                Line::of(format!("would point {socket} at {ours}")).dim(" (one password)"),
                undo(),
            ],
            DefaultDid::Took => vec![
                Mark::TICK.line().text(format!("  {socket} → {ours}")),
                undo(),
            ],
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

/// Another runtime holds the default socket: refused, named, nothing changed.
#[must_use]
pub fn held(s: &DefaultSocket, inv: &Invocation) -> Problem {
    let name = s.holder.name();
    let shell = format!("eval \"$({})\"", inv.cmd("shell-init"));
    if s.live {
        return Problem::new(
            codes::SOCKET_HELD,
            format!("{} belongs to {name}, which is running", s.path),
        )
        .note(format!(
            "taking it would break {name} for every tool that uses it"
        ))
        .fix(format!(
            "quit {name} first, or use this shell only:\n{shell}"
        ));
    }
    let link = s
        .target
        .as_ref()
        .map(|t| format!(" (a link to {t})"))
        .unwrap_or_default();
    let how = match s.holder {
        Holder::DockerDesktop => {
            "turn off Docker Desktop's Settings › Advanced › \"Allow the default Docker socket to be used\", or quit it for good"
        }
        Holder::DockerEngine => {
            "stop and disable Docker Engine's socket: sudo systemctl disable --now docker.socket"
        }
        _ => {
            "stop the program that made it, or remove the link yourself once you are sure nothing uses it"
        }
    };
    Problem::new(
        codes::SOCKET_HELD,
        format!("{} belongs to {name}{link}", s.path),
    )
    .note(format!(
        "nothing answers on it now, but {name} would put it back when it starts, and the two would take turns"
    ))
    .note(how)
    .fix(format!("use this shell only: {shell}"))
}

/// On Linux a `docker.socket` unit means a Docker Engine owns the default socket, running or not.
#[must_use]
pub fn unit_holds(unit: &str, socket: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::SOCKET_HELD,
        format!("{socket} belongs to Docker Engine: its socket unit ({unit}) owns it"),
    )
    .note("stop and disable it first: sudo systemctl disable --now docker.socket")
    .fix(format!(
        "use this shell only: eval \"$({})\"",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docker::DEFAULT_SOCKET;

    fn plain(lines: &[Line]) -> Vec<String> {
        lines.iter().map(Line::plain).collect()
    }

    /// Board cli-13 (the dry run) and docker-05 (the take).
    #[test]
    fn the_dry_run_and_the_take_say_where_it_points_and_how_to_undo() {
        let ours = "/Users/you/.doze/containers/run/docker.sock";
        let home = Some("/Users/you");
        let inv = Invocation::dzc();
        assert_eq!(
            plain(&DefaultDid::WouldTake.lines(DEFAULT_SOCKET, ours, home, &inv)),
            [
                "would point /var/run/docker.sock at ~/.doze/containers/run/docker.sock (one password)",
                "undo: dzc default --undo",
            ]
        );
        assert_eq!(
            plain(&DefaultDid::Took.lines(DEFAULT_SOCKET, ours, home, &inv)),
            [
                "✓  /var/run/docker.sock → ~/.doze/containers/run/docker.sock",
                "undo: dzc default --undo",
            ]
        );
        assert_eq!(
            plain(&DefaultDid::GaveBack { was: None }.lines(DEFAULT_SOCKET, ours, home, &inv)),
            ["✓  /var/run/docker.sock: removed the link (nothing was there before)"]
        );
        assert_eq!(DefaultDid::WouldGiveBack.word(), "give-back");
    }

    /// Board cli-13: Docker Desktop holds it and is running.
    #[test]
    fn a_running_holder_is_named_and_the_shell_way_offered() {
        let s = DefaultSocket {
            path: DEFAULT_SOCKET.into(),
            holder: Holder::DockerDesktop,
            target: Some("/Users/you/.docker/run/docker.sock".into()),
            live: true,
        };
        let p = held(&s, &Invocation::dzc());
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
            Some("quit Docker Desktop first, or use this shell only:\neval \"$(dzc shell-init)\"")
        );
    }

    /// A holder that is not answering is still not taken from: it would put the link back when it starts.
    #[test]
    fn a_holder_that_is_not_running_is_still_left_alone() {
        let s = DefaultSocket {
            path: DEFAULT_SOCKET.into(),
            holder: Holder::DockerDesktop,
            target: Some("/Users/me/.docker/run/docker.sock".into()),
            live: false,
        };
        let p = held(&s, &Invocation::doze());
        assert_eq!(
            p.message,
            "/var/run/docker.sock belongs to Docker Desktop (a link to /Users/me/.docker/run/docker.sock)"
        );
        assert!(p.notes[0].contains("the two would take turns"));
        assert_eq!(
            p.fix.as_deref(),
            Some("use this shell only: eval \"$(doze containers shell-init)\"")
        );
        let gone = nothing_to_give_back(DEFAULT_SOCKET, &Invocation::dzc());
        assert_eq!(
            gone.fix.as_deref(),
            Some("dzc status   (says who holds it now)")
        );
    }
}
