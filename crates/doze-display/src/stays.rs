//! Why an instance never sleeps: the one place its three reasons are put into words.

use crate::model::Instance;

/// All a row has room for.
pub const RUNS_ON: &str = "runs until stopped";

/// Why an instance never sleeps on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stays {
    /// `sleep = "never"`.
    Told,
    /// It has no port for a connection to wake it by.
    NoPort,
    /// It holds its port itself (`direct = true`, or a module doze does not sit in front of).
    OwnPort,
    /// A daemon that does not say.
    #[default]
    Unsaid,
}

impl Stays {
    /// The wire's word (`InstanceView::stays`).
    #[must_use]
    pub fn parse(s: &str) -> Stays {
        match s {
            "told" => Stays::Told,
            "no_port" => Stays::NoPort,
            "own_port" => Stays::OwnPort,
            _ => Stays::Unsaid,
        }
    }
}

/// `runs until stopped: doze.hcl says sleep = "never"`; `None` for one that sleeps.
#[must_use]
pub fn stays_up(v: &Instance) -> Option<String> {
    let why = match v.stays {
        _ if !v.always_on => return None,
        Stays::Told => "doze.hcl says sleep = \"never\"",
        Stays::NoPort => "it has no port, so no connection could wake it",
        Stays::OwnPort => "it holds its port itself, so doze could not wake it on a connection",
        Stays::Unsaid => "it never sleeps on its own",
    };
    Some(format!("{RUNS_ON}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_is_said_as_it_is() {
        let of = |word: &str, always_on| {
            stays_up(&Instance {
                always_on,
                stays: Stays::parse(word),
                ..Instance::default()
            })
        };
        for (word, says) in [
            ("told", "doze.hcl says sleep = \"never\""),
            ("no_port", "no port"),
            ("own_port", "holds its port itself"),
            ("", "never sleeps on its own"),
        ] {
            let said = of(word, true).unwrap();
            assert!(said.starts_with(RUNS_ON) && said.contains(says), "{said}");
            assert_eq!(said.contains("no port"), word == "no_port", "{said}");
        }
        assert_eq!(of("told", false), None);
    }
}
