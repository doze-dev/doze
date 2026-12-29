//! A container that ended and starts again by itself: its restart rule (`--restart always`) says so. It is not one
//! that waits for a person, and no surface may say that it is.

use crate::Container;
use crate::ending::Ending;
use doze_containers_proto::control::ContainerPhase;
use doze_runspec::RestartPolicy;

/// The state word of one between an end and its next start.
pub const RESTARTING: &str = "restarting";

/// Its exit code, while `c` ended by itself. One that someone stopped stays down whatever its rule is.
fn ended(c: &Container) -> Option<i32> {
    let (ContainerPhase::Exited, Some(code)) = (crate::container::phase(c), c.exit_code) else {
        return None;
    };
    let by_itself = matches!(
        Ending::of_container(c, code),
        Ending::Exited | Ending::Crashed | Ending::OutOfMemory
    );
    let asked = c.stopped_by.as_deref().is_some_and(|by| !by.is_empty());
    (by_itself && !asked).then_some(code)
}

/// Whether `c` is down only until its rule starts it again. A rule with an end to it (`on-failure:5`) is not counted
/// here: the engine does not say how many of its tries are left.
#[must_use]
pub fn again(c: &Container) -> bool {
    let Some(code) = ended(c) else { return false };
    match c.request.restart {
        RestartPolicy::Always | RestartPolicy::UnlessStopped => true,
        RestartPolicy::OnFailure { max_retries: 0 } => code != 0,
        RestartPolicy::OnFailure { .. } | RestartPolicy::No => false,
    }
}

/// What follows its end, for its page: `It starts again by itself (--restart always).`; `None` when nothing does.
#[must_use]
pub fn sentence(c: &Container) -> Option<String> {
    let code = ended(c)?;
    let rule = match c.request.restart {
        RestartPolicy::Always => "always".to_owned(),
        RestartPolicy::UnlessStopped => "unless-stopped".to_owned(),
        RestartPolicy::OnFailure { .. } if code == 0 => return None,
        RestartPolicy::OnFailure { max_retries: 0 } => "on-failure".to_owned(),
        RestartPolicy::OnFailure { max_retries: n } => {
            let times =
                crate::format::count(usize::try_from(n).unwrap_or(usize::MAX), "time", "times");
            return Some(format!(
                "It starts again by itself, at most {times} (--restart on-failure:{n})."
            ));
        }
        RestartPolicy::No => return None,
    };
    Some(format!("It starts again by itself (--restart {rule})."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;
    use crate::ending;

    fn down(code: i32, restart: RestartPolicy) -> Container {
        let mut c = container("api", ContainerPhase::Exited);
        c.exit_code = Some(code);
        c.request.restart = restart;
        c
    }

    #[test]
    fn a_container_between_two_starts_is_restarting() {
        use RestartPolicy::{Always, No, OnFailure, UnlessStopped};
        let said = |c: &Container| (ending::state(c), ending::word(c), sentence(c));
        for (code, rule, state, typed) in [
            (1, Always, "restarting (1)", "always"),
            (0, Always, "restarting (0)", "always"),
            (139, UnlessStopped, "restarting (139)", "unless-stopped"),
            (
                2,
                OnFailure { max_retries: 0 },
                "restarting (2)",
                "on-failure",
            ),
        ] {
            let after = format!("It starts again by itself (--restart {typed}).");
            assert_eq!(
                said(&down(code, rule)),
                (state.to_owned(), "restarting", Some(after))
            );
        }
        for (code, rule) in [(1, No), (0, OnFailure { max_retries: 0 })] {
            let state = format!("exited ({code})");
            assert_eq!(said(&down(code, rule)), (state, "exited", None));
        }
        // How many tries are left is not known: said as it is, with the rule.
        assert_eq!(
            said(&down(1, OnFailure { max_retries: 5 })),
            (
                "exited (1)".to_owned(),
                "exited",
                Some("It starts again by itself, at most 5 times (--restart on-failure:5).".into())
            )
        );
    }

    #[test]
    fn one_that_someone_stopped_stays_down() {
        for code in [0, 1, 137, 143] {
            let mut c = down(code, RestartPolicy::Always);
            c.stopped_by = Some("docker stop".into());
            assert!(!again(&c), "{code}");
            assert_eq!(sentence(&c), None, "{code}");
        }
        assert!(!again(&container("api", ContainerPhase::Running)));
    }
}
