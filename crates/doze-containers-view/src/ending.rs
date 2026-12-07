//! How a container that exited ended, in words, once for every surface (the CLI's list, the live view, its logs,
//! the container's page in the app): `exited (0)`, `exited (1)`, `killed (137)`, `crashed (139)`, and
//! `out of memory (137)` only when the engine says the kernel killed it for memory. An exit code above 128 is
//! the shell's way of saying a signal ended the process; the code is always kept beside the word.

use doze_containers_proto::control::{ContainerPhase, ContainerView};

/// How a process's end is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// It ended by itself, with its code (`0` is success).
    Exited,
    /// SIGKILL (137): something killed it, and nothing it could do about it.
    Killed,
    /// The engine says the kernel killed it for want of memory (`ContainerView::oom`).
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

    /// Whether it ended well: only an exit by itself with code 0.
    #[must_use]
    pub const fn clean(self, code: i32) -> bool {
        matches!(self, Ending::Exited) && code == 0
    }
}

/// How `c` ended, `killed (137)`, while it is exited with a code; `None` otherwise.
#[must_use]
pub fn ending(c: &ContainerView) -> Option<String> {
    match (c.phase, c.exit_code) {
        (ContainerPhase::Exited, Some(code)) => {
            Some(format!("{} ({code})", Ending::of(code, c.oom).word()))
        }
        _ => None,
    }
}

/// How `c` ended, as a sentence for its page, without the stop: `It exited with code 1`, `It was killed (137)`,
/// `It crashed (139)`, `It ran out of memory and was killed (137)`; `None` unless it is exited with a code.
#[must_use]
pub fn sentence(c: &ContainerView) -> Option<String> {
    let (ContainerPhase::Exited, Some(code)) = (c.phase, c.exit_code) else {
        return None;
    };
    Some(match Ending::of(code, c.oom) {
        Ending::Exited => format!("It exited with code {code}"),
        Ending::OutOfMemory => format!("It ran out of memory and was killed ({code})"),
        Ending::Crashed => format!("It crashed ({code})"),
        e => format!("It was {} ({code})", e.word()),
    })
}

/// The state word of `c` where an exit is said by how it ended: [`ending`], else [`crate::container::state_word`].
#[must_use]
pub fn state(c: &ContainerView) -> String {
    ending(c).unwrap_or_else(|| crate::container::state_word(c.phase).to_owned())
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
        assert_eq!(sentence(&gone).as_deref(), Some("It crashed (139)"));
        gone.exit_code = Some(137);
        assert_eq!(sentence(&gone).as_deref(), Some("It was killed (137)"));
        gone.oom = Some(true);
        assert_eq!(
            sentence(&gone).as_deref(),
            Some("It ran out of memory and was killed (137)")
        );
    }
}
