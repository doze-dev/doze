//! How a container that exited ended, in words, once for every surface (the CLI's list, the live view, its logs,
//! the container's page in the app): `exited (0)`, `exited (1)`, `killed (137)`, `crashed (139)`, and
//! `out of memory (137)` only when the engine says the kernel killed it for memory. An exit code above 128 is
//! the shell's way of saying a signal ended the process; the code is always kept beside the word.

use crate::Container;
use crate::invocation::Invocation;
use doze_containers_proto::control::ContainerPhase;

/// How a process's end is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// It ended by itself, with its code (`0` is success).
    Exited,
    /// SIGKILL (137): something killed it, and nothing it could do about it.
    Killed,
    /// The engine says the kernel killed it for want of memory (`Container::oom`).
    OutOfMemory,
    /// A signal of its own fault: SIGSEGV (139), SIGABRT (134), SIGBUS (135), SIGILL (132), SIGFPE (136).
    Crashed,
    /// SIGTERM (143): asked to stop, and it did.
    Stopped,
    /// SIGINT (130): interrupted, as ctrl-c does.
    Interrupted,
}

impl Ending {
    /// The ending of exit code `code`; `oom` is the engine's word on memory (absent: it does not say).
    #[must_use]
    pub fn of(code: i32, oom: Option<bool>) -> Ending {
        if oom == Some(true) {
            return Ending::OutOfMemory;
        }
        match code {
            137 => Ending::Killed,
            132 | 134 | 135 | 136 | 139 => Ending::Crashed,
            143 => Ending::Stopped,
            130 => Ending::Interrupted,
            _ => Ending::Exited,
        }
    }

    /// Its word: `exited`, `killed`, `out of memory`, `crashed`, `stopped`, `interrupted`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Ending::Exited => "exited",
            Ending::Killed => "killed",
            Ending::OutOfMemory => "out of memory",
            Ending::Crashed => "crashed",
            Ending::Stopped => "stopped",
            Ending::Interrupted => "interrupted",
        }
    }

    /// The ending of `c`, once exited with a code: as [`Ending::of`], and an exit someone asked for
    /// (`Container::stopped_by`) that the code alone would call `exited` is `stopped`, as is a stop someone
    /// asked for that the engine had to end with SIGKILL after the grace ([`forced`]).
    #[must_use]
    pub fn of_container(c: &Container, code: i32) -> Ending {
        match Ending::of(code, c.oom) {
            Ending::Exited if c.stopped_by.as_deref().is_some_and(|b| !b.is_empty()) => {
                Ending::Stopped
            }
            Ending::Killed if code == 137 && forced(c).is_some() => Ending::Stopped,
            e => e,
        }
    }

    /// Whether it ended well: only an exit by itself with code 0.
    #[must_use]
    pub const fn clean(self, code: i32) -> bool {
        matches!(self, Ending::Exited) && code == 0
    }
}

/// The grace, in seconds, after which a stop someone asked for ended `c` with SIGKILL, as the engine says
/// (`Container::killed_after_secs`): while it is exited with 137, and not for want of memory. `None` for a
/// crash, a kill nobody asked for, out of memory, and from an engine that does not say.
#[must_use]
pub fn forced(c: &Container) -> Option<u32> {
    match (c.phase, c.exit_code) {
        (ContainerPhase::Exited, Some(137)) if c.oom != Some(true) => c.killed_after_secs,
        _ => None,
    }
}

/// `ended after 10 s`: the quiet note beside the state word of a stop that needed SIGKILL ([`forced`]), short
/// enough for the list's State column at 1280 px; the container's page says the whole of it ([`sentence`]).
#[must_use]
pub fn forced_note(c: &Container) -> Option<String> {
    forced(c).map(|secs| match secs {
        0 => "ended at once".to_owned(),
        n => format!("ended after {n} s"),
    })
}

/// How `c` ended, `killed (137)`, while it is exited with a code; `None` otherwise.
#[must_use]
pub fn ending(c: &Container) -> Option<String> {
    match (crate::container::phase(c), c.exit_code) {
        (ContainerPhase::Exited, Some(code)) => {
            Some(format!("{} ({code})", Ending::of_container(c, code).word()))
        }
        _ => None,
    }
}

/// How `c` ended, as a sentence for its page, without the stop: `It exited with code 1`, `It was killed (137)`,
/// `It crashed (139)`, `It ran out of memory and was killed (137)`, and who stopped it when the engine says (`It
/// was stopped by docker stop (0)`); `None` unless it is exited with a code.
#[must_use]
pub fn sentence(c: &Container, inv: &Invocation) -> Option<String> {
    let (ContainerPhase::Exited, Some(code)) = (c.phase, c.exit_code) else {
        return None;
    };
    let by = crate::who::stopped_by(c, inv)
        .map(|b| format!(" {b}"))
        .unwrap_or_default();
    Some(match Ending::of_container(c, code) {
        Ending::Exited => format!("It exited with code {code}"),
        Ending::OutOfMemory => format!("It ran out of memory and was killed ({code})"),
        Ending::Crashed => format!("It crashed ({code})"),
        e => match forced(c) {
            Some(0) => format!(
                "It was {}{by}: it didn't exit on its own, so it was ended at once ({code})",
                e.word()
            ),
            Some(n) => format!(
                "It was {}{by}: it didn't exit on its own, so it was ended after {n} s ({code})",
                e.word()
            ),
            None => format!("It was {}{by} ({code})", e.word()),
        },
    })
}

/// The state word of `c` alone, for a tile or a row with no room for the code: `stopped`, `killed`, `crashed`,
/// `out of memory` once it is exited with a code, else [`crate::container::state_word`].
#[must_use]
pub fn word(c: &Container) -> &'static str {
    match (crate::container::phase(c), c.exit_code) {
        _ if crate::restarting::is(c) => crate::container::state(c),
        (ContainerPhase::Exited, Some(code)) => Ending::of_container(c, code).word(),
        (phase, _) => crate::container::state_word(phase),
    }
}

/// The state word of `c` where an exit is said by how it ended: `restarting (1)` between two tries, [`ending`], else [`crate::container::state_word`].
#[must_use]
pub fn state(c: &Container) -> String {
    crate::restarting::state(c)
        .or_else(|| ending(c))
        .unwrap_or_else(|| crate::container::state(c).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;

    fn ended(code: i32, oom: Option<bool>) -> Option<String> {
        let mut c = container("job", ContainerPhase::Exited);
        c.exit_code = Some(code);
        c.oom = oom;
        ending(&c)
    }

    #[test]
    fn an_ending_is_named_from_its_code_and_keeps_the_code() {
        for (code, said) in [
            (0, "exited (0)"),
            (1, "exited (1)"),
            (2, "exited (2)"),
            (137, "killed (137)"),
            (139, "crashed (139)"),
            (134, "crashed (134)"),
            (135, "crashed (135)"),
            (132, "crashed (132)"),
            (136, "crashed (136)"),
            (143, "stopped (143)"),
            (130, "interrupted (130)"),
            (255, "exited (255)"),
        ] {
            assert_eq!(ended(code, None).as_deref(), Some(said), "{code}");
        }
    }

    #[test]
    fn out_of_memory_only_when_the_engine_says_so() {
        assert_eq!(ended(137, None).as_deref(), Some("killed (137)"));
        assert_eq!(ended(137, Some(false)).as_deref(), Some("killed (137)"));
        assert_eq!(
            ended(137, Some(true)).as_deref(),
            Some("out of memory (137)")
        );
        assert!(Ending::of(0, None).clean(0));
        assert!(!Ending::of(137, None).clean(137));
    }

    #[test]
    fn only_an_exited_container_with_a_code_has_an_ending() {
        let mut c = container("web", ContainerPhase::Running);
        c.exit_code = Some(137);
        assert_eq!(ending(&c), None);
        assert_eq!(state(&c), "awake");
        let mut gone = container("job", ContainerPhase::Exited);
        assert_eq!(ending(&gone), None);
        assert_eq!(state(&gone), "exited");
        gone.exit_code = Some(139);
        assert_eq!(state(&gone), "crashed (139)");
        let said = |c: &Container| sentence(c, &Invocation::DZC);
        assert_eq!(said(&gone).as_deref(), Some("It crashed (139)"));
        gone.exit_code = Some(137);
        assert_eq!(said(&gone).as_deref(), Some("It was killed (137)"));
        gone.oom = Some(true);
        assert_eq!(
            said(&gone).as_deref(),
            Some("It ran out of memory and was killed (137)")
        );
        assert_eq!(word(&gone), "out of memory");
    }

    #[test]
    fn an_exit_someone_asked_for_reads_stopped_and_names_who() {
        let mut c = container("happy_kare", ContainerPhase::Exited);
        c.exit_code = Some(0);
        assert_eq!((state(&c), word(&c)), ("exited (0)".to_owned(), "exited"));
        c.stopped_by = Some("app".into());
        assert_eq!((state(&c), word(&c)), ("stopped (0)".to_owned(), "stopped"));
        assert_eq!(
            sentence(&c, &Invocation::DZC).as_deref(),
            Some("It was stopped by the app (0)")
        );
        c.exit_code = Some(137);
        c.stopped_by = Some("docker kill".into());
        assert_eq!(state(&c), "killed (137)", "the code's own word stays");
        assert_eq!(
            sentence(&c, &Invocation::DZC).as_deref(),
            Some("It was killed by docker kill (137)")
        );
        c.phase = ContainerPhase::Running;
        assert_eq!(word(&c), "awake");
    }
}
