//! Why a stack did not load, as the daemon leaves it in its log and as `doze up`, which started that daemon, reads it
//! there: a mistake in doze.hcl, or a module that no network was there to download. Neither is a fault of doze's.

use doze_config::error::{MISTAKE, UNREACHED};

/// `e` in the daemon's words. A mistake with no line to point at says that it is one, too.
pub(crate) fn said(e: &doze_config::Error) -> String {
    let text = e.to_string();
    if e.is_invalid() && !text.starts_with(MISTAKE) {
        return format!("{MISTAKE}\n\n{text}");
    }
    text
}

/// What the last lines of a daemon that did not start say of its stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotLoaded {
    /// doze.hcl has a mistake: what, and where when that is known.
    Mistake(String),
    /// A module's build was not downloaded, as nothing answered.
    Unreached { module: String, why: String },
}

impl NotLoaded {
    /// Reads `said`, which ends in what the daemon wrote. `None`: it is about something else.
    pub fn of(said: &str) -> Option<NotLoaded> {
        if let Some((_, what)) = said.rsplit_once(MISTAKE) {
            return Some(NotLoaded::Mistake(what.trim().to_owned()));
        }
        let (before, why) = said.rsplit_once(UNREACHED)?;
        let module = before.rsplit(' ').next().unwrap_or_default().to_owned();
        let why = why.lines().next().unwrap_or_default().to_owned();
        Some(NotLoaded::Unreached { module, why })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_and_a_missing_network_are_told_from_a_daemon_that_broke() {
        let exited = "daemon (pid 7) exited during startup (exit status 1): recent log:\n";
        let port = doze_config::Error::msg("port conflict: \"a\" and \"b\" both use 127.0.0.1:80");
        assert_eq!(
            NotLoaded::of(&format!("{exited}doze daemon: {}", said(&port))),
            Some(NotLoaded::Mistake(
                "port conflict: \"a\" and \"b\" both use 127.0.0.1:80".into()
            ))
        );
        let why = "fetching module index doze/aws/index.yaml: registry.test: no DNS answer";
        assert!(doze_fetch::child::unreached(why));
        assert!(!doze_fetch::child::unreached(
            "module doze/awz is not published in the registry (registry.test serves no index)"
        ));
        assert_eq!(
            NotLoaded::of(&format!("{exited}doze daemon: the aws{UNREACHED}{why}\n")),
            Some(NotLoaded::Unreached {
                module: "aws".into(),
                why: why.into()
            })
        );
        assert_eq!(
            NotLoaded::of(&format!("{exited}doze daemon: no space left")),
            None
        );
    }
}
