//! What the standalone program (`dzc`) says when a step must run as root (`default`, and `install` and `uninstall`
//! on Linux): it asks through `sudo` in the terminal it was typed in, and nowhere else. Doze has its own way to ask
//! (the system's prompt, from the app), so these words are the standalone door's only. Also the one thing it cannot
//! start without: a home to find the engine under.

use crate::problem::{Problem, codes};

/// The line `sudo` prints when it asks for the password: what the password is for.
#[must_use]
pub fn sudo_prompt(what: &str) -> String {
    format!("Password to {what} (sudo): ")
}

/// No terminal to ask in: the step is not run, and the person runs the command again in one.
#[must_use]
pub fn no_terminal(what: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!(
            "could not {what}: it runs as root, and there is no terminal to ask for the password in"
        ),
    )
    .fix("run the same command in a terminal")
}

/// `sudo` itself could not be started.
#[must_use]
pub fn no_sudo(what: &str, why: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("could not {what}: sudo could not be run ({why})"),
    )
    .note("the step runs as root, and this program asks for root through sudo only")
}

/// sudo refused (a wrong password three times, a person not in sudoers), after it has said why.
#[must_use]
pub fn refused(what: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("could not {what}: sudo did not run it, so nothing was changed as root"),
    )
}

/// The step as root ended with `code` (`None`: by a signal).
#[must_use]
pub fn failed(what: &str, code: Option<i32>) -> Problem {
    let how = code.map_or_else(
        || "was stopped by a signal".to_owned(),
        |c| format!("exited {c}"),
    );
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("could not {what}: the step as root {how}"),
    )
    .note("what it said is above")
}

/// Run under sudo, and it could not go on as the person who ran it.
#[must_use]
pub fn not_you(why: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("this works on your own files, and under sudo it could not go on as you: {why}"),
    )
    .fix("run it without sudo: it asks for your password itself")
}

/// Neither `DOZE_HOME` nor `HOME` is set: there is nowhere to look for the engine.
#[must_use]
pub fn no_home() -> Problem {
    Problem::new(
        codes::HOME_UNUSABLE,
        "no home directory: the engine's folders are under ~/.doze, and HOME is not set",
    )
    .fix("set HOME, or DOZE_HOME to the folder the engine is under")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_names_the_step_and_its_class() {
        let p = not_you("no user on this machine has the id 7");
        assert!(
            p.message
                .ends_with("as you: no user on this machine has the id 7")
        );
        assert_eq!(p.code, codes::ENGINE_MACHINE);
        let p = no_terminal("point /var/run/docker.sock at Doze Containers");
        assert_eq!(
            p.message,
            "could not point /var/run/docker.sock at Doze Containers: it runs as root, and there is no terminal \
             to ask for the password in"
        );
        assert_eq!((p.code.exit, p.code.kind), (10, "machine"));
        assert_eq!(
            failed("remove Doze Containers", Some(1)).message,
            "could not remove Doze Containers: the step as root exited 1"
        );
        assert!(
            failed("x", None)
                .message
                .ends_with("was stopped by a signal")
        );
        assert_eq!(
            no_sudo("x", "No such file or directory").message,
            "could not x: sudo could not be run (No such file or directory)"
        );
        assert_eq!(no_home().code.id, "DZ0401");
        assert_eq!(
            sudo_prompt("give it back"),
            "Password to give it back (sudo): "
        );
    }
}
