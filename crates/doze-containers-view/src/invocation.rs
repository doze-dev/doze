//! How the program was typed, and on what: the two things a sentence about a command or "this Mac" depends on.

/// The front door a person came through: `dzc …` (doze-containers on its own) or `doze containers …` (inside
/// Doze). Every line that names a command names it as this person can type it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invocation {
    program: &'static str,
}

impl Invocation {
    /// [`Invocation::dzc`], as a constant.
    pub const DZC: Invocation = Invocation::dzc();
    /// [`Invocation::doze`], as a constant.
    pub const DOZE: Invocation = Invocation::doze();

    /// The standalone command, `dzc`.
    #[must_use]
    pub const fn dzc() -> Invocation {
        Invocation { program: "dzc" }
    }

    /// Inside the doze CLI: `doze containers`.
    #[must_use]
    pub const fn doze() -> Invocation {
        Invocation {
            program: "doze containers",
        }
    }

    /// What was typed to get here: `dzc`, or `doze containers`.
    #[must_use]
    pub const fn program(&self) -> &'static str {
        self.program
    }

    /// A command of this program: `cmd("clean --dry-run")` is `dzc clean --dry-run`; `cmd("")` is the list.
    #[must_use]
    pub fn cmd(&self, rest: &str) -> String {
        if rest.is_empty() {
            self.program.to_owned()
        } else {
            format!("{} {rest}", self.program)
        }
    }

    /// Whether this is the standalone command.
    #[must_use]
    pub fn standalone(&self) -> bool {
        self.program == "dzc"
    }
}

/// The system the engine runs on, for the words that differ: a Mac has a VM that sleeps, Linux has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// macOS: containers run in a VM that wakes and sleeps.
    Mac,
    /// Linux: containers run directly; the engine always reads awake.
    Linux,
}

impl Os {
    /// The system this program was built for.
    #[must_use]
    pub const fn here() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }

    /// "this Mac" on a Mac, "this machine" elsewhere.
    #[must_use]
    pub const fn this_machine(self) -> &'static str {
        match self {
            Os::Mac => "this Mac",
            Os::Linux => "this machine",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_front_door_names_its_own_commands() {
        assert_eq!(Invocation::dzc().cmd("stop --force"), "dzc stop --force");
        assert_eq!(
            Invocation::doze().cmd("stop --force"),
            "doze containers stop --force"
        );
        assert_eq!(Invocation::dzc().cmd(""), "dzc");
        assert_eq!(Invocation::doze().cmd("-a"), "doze containers -a");
        assert!(Invocation::dzc().standalone() && !Invocation::doze().standalone());
        assert_eq!(Os::Mac.this_machine(), "this Mac");
    }
}
