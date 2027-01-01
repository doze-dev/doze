//! What is said of a shared container. No sentence has a value of `env` in it.

use doze_config::Differs;
use doze_control::{ShareDiffers, ShareProject};

/// `a`, `a and b`, `a, b and c`.
pub(super) fn list(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The projects by name, with the folder of each whose name another has too.
fn named(all: &[ShareProject], me: Option<&ShareProject>) -> Vec<String> {
    let same = |p: &&ShareProject, name: &str| p.name == name;
    all.iter()
        .map(|p| {
            let twice = all.iter().filter(|o| same(o, &p.name)).count() > 1;
            if twice || me.is_some_and(|m| m.name == p.name) {
                format!("{} ({})", p.name, p.dir)
            } else {
                p.name.clone()
            }
        })
        .collect()
}

/// [`named`], as words.
pub(super) fn projects(all: &[ShareProject]) -> String {
    list(&named(all, None))
}

/// Those whose folder has no doze.hcl, a sentence each.
pub(super) fn unwritten(all: &[ShareProject]) -> Vec<String> {
    let said = |p: &ShareProject| doze_projects::shared::no_file(&p.name, &p.dir);
    all.iter().filter_map(said).collect()
}

fn uses(all: &[ShareProject]) -> &'static str {
    if all.len() == 1 { "uses" } else { "use" }
}

/// Why it is not given: others use it with other settings. In doze-config's words, as the CLI and the app say it.
pub(super) fn differs(name: &str, d: &ShareDiffers, me: &ShareProject) -> String {
    let said = Differs {
        projects: named(&d.projects, Some(me)),
        settings: d.settings.clone(),
        unwritten: unwritten(&d.projects),
        unseen: Vec::new(),
    };
    format!("{}; {}", said.sentence(name), said.fix(name, &me.name))
}

pub(super) fn not_a_user(project: &str, name: &str) -> String {
    format!("{project} does not use the shared container {name}")
}

pub(super) fn unknown(name: &str) -> String {
    format!("there is no shared container {name}")
}

/// The lock of the daemon that runs them could not be looked at.
pub(super) const NO_LOCK: &str = "it cannot be told whether a daemon runs the shared containers";

/// Its settings on the record are none that this doze can use.
pub(super) fn unread(why: &str) -> String {
    format!(
        "its settings on the record cannot be read: {why}. A project that is the only one to use it writes its own there when it starts; for several, `doze up --change-shared` does"
    )
}

pub(super) fn not_here(name: &str, why: &str) -> String {
    format!("the shared container {name} is not available: {why}")
}

/// What its new settings need cannot be had, which was seen before anything of it was touched.
pub(super) fn not_changed(name: &str, why: &str) -> String {
    format!("the shared container {name} is not changed, and runs on as it was: {why}")
}

/// It did not start, or not in time. `why` often begins with its name, which is said once.
pub(super) fn not_ready(name: &str, why: &str) -> String {
    let after = why.strip_prefix(name);
    match after.filter(|rest| rest.starts_with([' ', ':'])) {
        Some(rest) => format!("the shared container {name}{rest}"),
        None => format!("the shared container {name}: {why}"),
    }
}

/// Why a project's own start waits for it in vain, as its daemon said it: with its name, once.
pub(super) fn wanting(name: &str, why: &str) -> String {
    match why.contains(&format!("the shared container {name}")) {
        true => why.to_owned(),
        false => format!("the shared container {name}: {why}"),
    }
}

/// It has an address of its own, and could not be given to a project at 127.0.0.1 too.
pub(super) fn no_port(name: &str, project: &str, why: &str) -> String {
    format!(
        "the shared container {name} is reached here by its name, which {project} cannot use, and it could not listen on 127.0.0.1 for it: {why}"
    )
}

pub(super) fn off(name: &str) -> String {
    format!("the shared container {name} is off; `doze containers on {name}` turns it on")
}

/// Why it cannot be deleted.
pub(super) fn in_use(name: &str, by: &[ShareProject]) -> String {
    let said = format!("{} {} the shared container {name}", projects(by), uses(by));
    let unwritten = unwritten(by);
    if unwritten.len() == by.len() {
        return format!(
            "{said}, and {}. `doze containers rm {name}` at a terminal asks whether to let go of it",
            list(&unwritten)
        );
    }
    std::iter::once(said)
        .chain(unwritten)
        .chain(["Take it out of doze.hcl there first, and start that project again".to_owned()])
        .collect::<Vec<_>>()
        .join(". ")
}

/// The engine did not delete it.
pub(super) fn not_gone(name: &str, why: &str) -> String {
    format!("the shared container {name} was stopped and not deleted: {why}")
}

/// It was deleted, and `volumes` were not.
pub(super) fn removed(name: &str, volumes: &[String]) -> String {
    match volumes {
        [] => format!(
            "the shared container {name} is gone, with all that was in it: it had no volume"
        ),
        _ => format!(
            "the shared container {name} is gone; its data stays in {}, and is used again by the next one of this name",
            list(volumes)
        ),
    }
}

/// It was deleted with everything in it.
pub(super) fn removed_whole(name: &str) -> String {
    format!("the shared container {name} is gone, with everything in it")
}

/// `said` of a container by what knows any stack's, with the commands that a shared one has.
pub(crate) fn in_its_words(name: &str, said: &str) -> String {
    ["reset", "on", "restart"]
        .into_iter()
        .fold(said.to_owned(), |said, verb| {
            let of = |by: &str| format!("`{by} {verb} {name}`");
            said.replace(&of("doze"), &of("doze containers"))
        })
}

/// Why nobody is let in to it yet.
pub(super) fn waits(name: &str, on: &[ShareProject]) -> String {
    if on.is_empty() {
        return format!(
            "the data in the shared container {name} is new, and nobody is waited for any more: it takes connections in a moment"
        );
    }
    format!(
        "the data in the shared container {name} is new, and nothing connects to it before {} stopped what uses it",
        projects(on)
    )
}

/// Why nobody is let in: it cannot be told whether its data is new.
pub(super) fn no_data(name: &str, why: &str) -> String {
    format!("it cannot be told which data the shared container {name} has: {why}")
}

/// Why nobody is let in, though nobody is waited for.
pub(super) fn not_opened(name: &str, why: &str) -> String {
    format!(
        "the shared container {name} is ready, and takes no connection before that is written down, which is tried again: {why}"
    )
}

/// Its port is another program's; `holder` is who, when that is known.
pub(super) fn port_taken(port: u16, holder: Option<&str>) -> String {
    let holder = holder.unwrap_or("another program");
    format!(
        "its port {port} on 127.0.0.1 is held by {holder}. Its projects' apps look for it there, so doze gives it no other: \
         it comes back once the port is free"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, dir: &str) -> ShareProject {
        ShareProject {
            name: name.into(),
            dir: dir.into(),
        }
    }

    #[test]
    fn its_name_is_said_once() {
        for (why, said) in [
            (
                "seeded was stopped while it was starting",
                "the shared container seeded was stopped while it was starting",
            ),
            (
                "seeded: exited (1)",
                "the shared container seeded: exited (1)",
            ),
            (
                "seeded-2 needs it",
                "the shared container seeded: seeded-2 needs it",
            ),
        ] {
            let first = not_ready("seeded", why);
            assert_eq!(first, said);
            assert_eq!(
                wanting("seeded", &first),
                said,
                "and in the project's own start"
            );
        }
        assert_eq!(
            wanting("seeded", "not ready within 1s"),
            "the shared container seeded: not ready within 1s"
        );
    }

    #[test]
    fn a_difference_names_who_and_what_and_both_ways_out() {
        let d = ShareDiffers {
            projects: vec![p("market", "/m")],
            settings: vec!["POSTGRES_PASSWORD".into()],
            unseen: Vec::new(),
        };
        assert_eq!(
            differs("postgres-18", &d, &p("shop", "/s")),
            "market uses the shared container \"postgres-18\" with other settings: POSTGRES_PASSWORD differs; write the settings as market has them, or give this one a name of its own, as in shared_name = \"shop-postgres-18\""
        );
        // Two of one name are told apart, and so is one that is called as the one that asks.
        let d = ShareDiffers {
            projects: vec![p("api", "/a"), p("shop", "/x")],
            settings: vec!["image".into(), "port".into(), "volume".into()],
            unseen: Vec::new(),
        };
        let said = differs("db", &d, &p("shop", "/s"));
        assert!(
            said.starts_with("api and shop (/x) use the shared"),
            "{said}"
        );
        let two = [p("shop", "/a"), p("shop", "/b")];
        assert_eq!(projects(&two), "shop (/a) and shop (/b)");
    }
}
