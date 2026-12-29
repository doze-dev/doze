//! Docker's commands that are not among the containers' own: what each is called here, or that Docker's own client does
//! it with this engine, so that a person who types one is told the way and not only that there is no such command.

use crate::invocation::Invocation;

/// The way to do what a command of Docker's does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elsewhere {
    /// Who does it.
    pub what: String,
    /// What to type.
    pub fix: String,
}

/// What Docker's client does with this engine and there is no command for here.
const CLIENTS: [&str; 26] = [
    "attach", "bake", "build", "builder", "buildx", "commit", "compose", "cp", "create", "diff",
    "events", "export", "history", "import", "load", "login", "logout", "manifest", "network",
    "pause", "port", "push", "rename", "save", "tag", "unpause",
];

/// What this engine refuses whoever asks.
const REFUSED: [&str; 8] = [
    "config", "node", "plugin", "search", "secret", "service", "stack", "swarm",
];

/// The way to do Docker's `word`, typed after the commands `under` (none, or `volume`). `None`: it is not one of
/// Docker's, or is a command here.
#[must_use]
pub fn elsewhere(under: &str, word: &str, inv: &Invocation) -> Option<Elsewhere> {
    let here = |what: &str, cmd: &str| {
        Some(Elsewhere {
            what: what.to_owned(),
            fix: inv.cmd(cmd),
        })
    };
    match (under, word) {
        ("volume", "prune") => here(
            "`clean --volumes` deletes the volumes nothing uses, and asks first",
            "clean --volumes",
        ),
        ("volume", "inspect") => here(
            "`volume ls -o json` says everything that is known of each volume",
            "volume ls -o json",
        ),
        ("", "stats") => here(
            "the live view has the memory and CPU of each container",
            "top",
        ),
        ("", "prune" | "system" | "df") => here(
            "`disk` says what is held, and `clean` gives back what no container uses",
            "disk",
        ),
        ("", "container") => here("the containers' commands need no word before them", "ps"),
        ("", "image") => here(
            "`images` lists them, `pull` fetches one, `rmi` removes one and `clean` all that nothing uses",
            "images",
        ),
        ("", "info" | "version") => here("`status` says what the engine is and does", "status"),
        ("", "wait") => here(
            "`run` without -d waits for its container, and `logs -f` until one ends",
            "logs -f <container>",
        ),
        ("", "update") => client(word, inv),
        ("", w) if CLIENTS.contains(&w) => client(w, inv),
        ("volume", "update") => client("volume update", inv),
        ("", w) if REFUSED.contains(&w) => here(
            "this engine does not do it; what works with it and what does not is listed",
            "doctor --docker",
        ),
        _ => None,
    }
}

/// What to type for `docker <args>` to reach this engine and not whichever the shell points at: two lines.
#[must_use]
pub fn by_client(args: &str, inv: &Invocation) -> String {
    format!("eval \"$({})\"\ndocker {args}", inv.cmd("shell-init"))
}

/// `word` by Docker's own client, pointed at this engine.
fn client(word: &str, inv: &Invocation) -> Option<Elsewhere> {
    let more = match word {
        "cp" => format!(
            " (a volume's files: `{}`)",
            inv.cmd("volume cp <volume> <folder>")
        ),
        _ => String::new(),
    };
    let docker = match word {
        "bake" => "buildx bake",
        w => w,
    };
    Some(Elsewhere {
        what: format!(
            "Docker's own client does it, with this engine once this shell points at it{more}"
        ),
        fix: by_client(&format!("{docker} …"), inv),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_command_of_dockers_is_told_who_does_it_in_the_words_of_the_front_door() {
        let build = elsewhere("", "build", &Invocation::dzc()).unwrap();
        assert_eq!(build.fix, "eval \"$(dzc shell-init)\"\ndocker build …");
        assert!(build.what.starts_with("Docker's own client does it"));
        let doze = Invocation::doze();
        assert_eq!(
            elsewhere("volume", "prune", &doze).unwrap().fix,
            "doze containers clean --volumes"
        );
        let cp = elsewhere("", "cp", &doze).unwrap();
        assert!(cp.what.contains("doze containers volume cp"), "{}", cp.what);
        assert_eq!(
            elsewhere("", "swarm", &doze).unwrap().fix,
            "doze containers doctor --docker"
        );
        assert_eq!(elsewhere("", "stat", &doze), None);
        assert_eq!(elsewhere("volume", "build", &doze), None);
    }
}
