//! The `.doze` names that a stack's programs were started with, and what is said of one whose names lead nowhere. A
//! program keeps the environment it began with, so names that are taken away from the machine leave it with addresses
//! that nobody answers for. This is the one place that says it, for `status`, `why`, the app, `--json` and the uninstall.

use doze_order::Order;

/// The condition's id (`InstanceView::checks`).
pub const NAMES_OFF: &str = "names_off";

/// What ends each name.
const ZONE: &str = ".doze";
/// What ends the common name of a container that projects share.
const SHARED: &str = ".shared.doze";

/// The names that a stack with the instances `all` has for containers that projects share.
#[must_use]
pub fn of_shared(all: &[crate::InstanceView]) -> Vec<String> {
    let own = all.iter().filter(|v| !v.shared.is_empty());
    own.map(|v| v.domain.clone()).collect()
}

/// The names in `texts`, each once, sorted.
pub fn names_in<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<String> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let mut all: Vec<String> = texts
        .flat_map(|text| text.split(move |c| !part(c)))
        .map(|host| host.trim_matches('.'))
        // `.doze` is a folder too, and `doze` no name.
        .filter(|host| host.strip_suffix(ZONE).is_some_and(|rest| !rest.is_empty()))
        .map(str::to_owned)
        .collect();
    all.order();
    all.dedup();
    all
}

/// What is wrong with a program that was given `names`, on a machine that leads names nowhere, and what to run. `None`: it
/// was given none. `shared` are the stack's own names for containers that projects share.
#[must_use]
pub fn said(names: &[String], shared: &[String]) -> Option<String> {
    let what = match names {
        [] => return None,
        [one] => format!("it was given {one}, and .doze names lead nowhere on this machine now"),
        [one, rest @ ..] => format!(
            "it was given {one} and {} more .doze name{}, which lead nowhere on this machine now",
            rest.len(),
            if rest.len() == 1 { "" } else { "s" }
        ),
    };
    // A shared container is reached at a port as well. A stack's own names are what its doze.hcl asked for.
    let of_shared = |n: &String| n.ends_with(SHARED) || shared.contains(n);
    let fix = match names.iter().all(of_shared) {
        true => "doze up gives it a port instead",
        false => "doze doctor --fix sets names up",
    };
    Some(format!("{what}: {fix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_in_an_environment_are_found_and_nothing_else_is() {
        let env = [
            "postgres://u:p@db.shared.doze:5432/x?y=1",
            "http://mail.shop.doze",
            "db.shared.doze",
            "/Users/me/.doze/projects/shop",
            "doze",
            "dozer.example.com",
            "a.doze.example.com",
        ];
        assert_eq!(
            names_in(env.into_iter()),
            ["db.shared.doze", "mail.shop.doze"]
        );
    }

    #[test]
    fn it_says_what_to_run_for_a_shared_containers_name_and_for_the_stacks_own() {
        let names = |all: &[&str]| -> Vec<String> { all.iter().map(|n| (*n).to_owned()).collect() };
        assert_eq!(said(&[], &[]), None);
        assert_eq!(
            said(&names(&["db.shared.doze"]), &[]).unwrap_or_default(),
            "it was given db.shared.doze, and .doze names lead nowhere on this machine now: doze up gives it a port instead"
        );
        assert_eq!(
            said(&names(&["db.shared.doze", "mail.shop.doze"]), &[]).unwrap_or_default(),
            "it was given db.shared.doze and 1 more .doze name, which lead nowhere on this machine now: doze doctor --fix sets names up"
        );
        // The stack's own name for a shared one.
        let own = names(&["db.shop.doze"]);
        for (shared, fix) in [
            (own.as_slice(), "doze up gives it a port instead"),
            (&[], "doze doctor --fix sets names up"),
        ] {
            let said = said(&own, shared).unwrap_or_default();
            assert!(said.ends_with(fix), "{said}");
        }
    }
}
