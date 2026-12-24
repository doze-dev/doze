//! What is said of a shared container. No sentence has a value of `environment` in it.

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
pub(super) fn projects(all: &[ShareProject], me: Option<&ShareProject>) -> String {
    let same = |p: &&ShareProject, name: &str| p.name == name;
    let names: Vec<String> = all
        .iter()
        .map(|p| {
            let twice = all.iter().filter(|o| same(o, &p.name)).count() > 1;
            if twice || me.is_some_and(|m| m.name == p.name) {
                format!("{} ({})", p.name, p.dir)
            } else {
                p.name.clone()
            }
        })
        .collect();
    list(&names)
}

fn uses(all: &[ShareProject]) -> &'static str {
    if all.len() == 1 { "uses" } else { "use" }
}

/// Why it is not given: others use it with other settings.
pub(super) fn differs(name: &str, d: &ShareDiffers, me: &ShareProject) -> String {
    let differ = if d.settings.len() == 1 {
        "is not the same"
    } else {
        "are not the same"
    };
    format!(
        "{} {} the shared container {name} with other settings: {} {differ}. Write the same settings in this project's doze.hcl, or give this one a shared_name of its own",
        projects(&d.projects, Some(me)),
        uses(&d.projects),
        list(&d.settings),
    )
}

pub(super) fn not_a_user(project: &str, name: &str) -> String {
    format!("{project} does not use the shared container {name}")
}

pub(super) fn unknown(name: &str) -> String {
    format!("there is no shared container {name}")
}

pub(super) fn not_here(name: &str, why: &str) -> String {
    format!("the shared container {name} is not available: {why}")
}

/// It did not start, or not in time.
pub(super) fn not_ready(name: &str, why: &str) -> String {
    format!("the shared container {name}: {why}")
}

pub(super) fn off(name: &str) -> String {
    format!("the shared container {name} is off; `doze containers on {name}` turns it on")
}

/// Why it cannot be deleted.
pub(super) fn in_use(name: &str, by: &[ShareProject]) -> String {
    format!(
        "{} {} the shared container {name}. Take it out of doze.hcl there first, and start that project again",
        projects(by, None),
        uses(by),
    )
}

/// The engine did not delete it.
pub(super) fn not_gone(name: &str, why: &str) -> String {
    format!("the shared container {name} was stopped and not deleted: {why}")
}

/// It was deleted, and `volumes` were not.
pub(super) fn removed(name: &str, volumes: &[String]) -> String {
    match volumes {
        [] => format!("the shared container {name} is gone, with all that was in it: it had no volume with a name"),
        _ => format!(
            "the shared container {name} is gone; its data stays in {}, and is used again by the next one of this name",
            list(volumes)
        ),
    }
}

/// Why nobody is let in to it yet.
pub(super) fn waits(name: &str, on: &[ShareProject]) -> String {
    format!(
        "the data in the shared container {name} is new, and nothing connects to it before {} stopped what uses it",
        projects(on, None)
    )
}

/// Why nobody is let in: it cannot be told whether its data is new.
pub(super) fn no_data(name: &str, why: &str) -> String {
    format!("it cannot be told which data the shared container {name} has: {why}")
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
    fn a_difference_names_who_and_what_and_both_ways_out() {
        let d = ShareDiffers {
            projects: vec![p("market", "/m")],
            settings: vec!["environment.POSTGRES_PASSWORD".into()],
        };
        assert_eq!(
            differs("postgres-18", &d, &p("shop", "/s")),
            "market uses the shared container postgres-18 with other settings: environment.POSTGRES_PASSWORD is not the same. Write the same settings in this project's doze.hcl, or give this one a shared_name of its own"
        );
        // Two of one name are told apart, and so is one that is called as the one that asks.
        let d = ShareDiffers {
            projects: vec![p("api", "/a"), p("shop", "/x")],
            settings: vec!["image".into(), "port".into(), "volume".into()],
        };
        let said = differs("db", &d, &p("shop", "/s"));
        assert!(said.starts_with("api and shop (/x) use the shared"), "{said}");
        assert!(said.contains("image, port and volume are not the same"));
        let two = [p("shop", "/a"), p("shop", "/b")];
        assert_eq!(projects(&two, None), "shop (/a) and shop (/b)");
    }
}
