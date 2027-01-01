//! The folders of this machine that containers may use, as far as a person meets them: a `-v` outside of them is refused.
//! The engine's sentence ends in an option for whoever starts the engine, which a person using doze never does.

use crate::problem::{Problem, codes};

/// The refusal of a folder that is not shared with containers, from the engine's words; `None` for any other refusal.
#[must_use]
pub fn refused(engine_said: &str) -> Option<Problem> {
    let (before, rest) =
        engine_said.split_once(" is not under a folder this engine shares with containers (")?;
    let folder = before
        .rsplit_once("\"bind\": ")
        .map_or(before, |(_, folder)| folder);
    let (shared, _) = rest.split_once(')')?;
    let shared: Vec<&str> = shared.split(", ").collect();
    Some(
        Problem::new(
            codes::ENGINE_REFUSED,
            format!(
                "containers cannot use {folder}: it is not in a folder that is shared with them"
            ),
        )
        .note(format!("shared are {}", shared.join(", ")))
        .fix("move it into one of those (your home folder is), or use a volume: -v NAME:/path"),
    )
}

/// `/Users/me/dat was not there, so it was made, empty`: said of a `-v` that may be a slip of the pen.
#[must_use]
pub fn made(folder: &str) -> crate::Line {
    crate::Line::of(format!("{folder} was not there, so it was made, empty"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_containers_proto::{ErrorCode, Fault};

    #[test]
    fn the_advice_is_one_a_person_can_follow() {
        let said = "invalid mount config for type \"bind\": /usr/share is not under a folder this engine shares \
                    with containers (/Users, /Volumes, /tmp, /var/folders); to allow it, start the engine with \
                    --share-root /usr/share";
        let p = crate::problem::fault(&Fault::new(ErrorCode::Invalid, said));
        assert_eq!(
            p.message,
            "containers cannot use /usr/share: it is not in a folder that is shared with them"
        );
        assert_eq!(p.notes, ["shared are /Users, /Volumes, /tmp, /var/folders"]);
        assert!(
            p.fix
                .is_some_and(|f| f.contains("-v NAME:/path") && !f.contains("share-root"))
        );
        assert_eq!(refused("no such image"), None);
    }
}
