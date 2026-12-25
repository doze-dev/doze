//! What the Grid says when nothing crosses: what it shows, why it is empty in this stack, and a few lines of doze.hcl,
//! made of the stack's own names, that would fill it. The app draws it in place of the table, never a table of blanks.

use doze_control::InstanceView;
use doze_display as words;

use super::and_list;
use super::grid::GridEmpty;

/// What the Grid is, said once for every empty case.
const WHAT: &str = "The Grid shows which app uses what: a row for each app, and a dot under each service it refers to.";

/// A database, as a stack that has nothing to refer to would declare it.
const DB: &str = "container \"db\" {\n  image = \"postgres:18\"\n  port  = 5432\n  env   = { POSTGRES_PASSWORD = \"dev\" }\n}\n\n";

/// The note under a table that leaves apps out: `web refers to nothing, and nothing refers to it, so it has no row.`
#[must_use]
pub fn apart_note<S: AsRef<str>>(apps: &[S]) -> String {
    match apps {
        [] => String::new(),
        [one] => format!(
            "{} refers to nothing, and nothing refers to it, so it has no row.",
            one.as_ref()
        ),
        more => format!(
            "{} refer to nothing, and nothing refers to them, so they have no rows.",
            and_list(more)
        ),
    }
}

/// How doze.hcl names an instance of this kind in a reference: `module.db`, `service.mailpit`, `container.search`.
pub(super) fn prefix(kind: &str) -> &'static str {
    match kind {
        "app" => "app",
        "service" => "service",
        "container" => "container",
        _ => "module",
    }
}

/// `MAIL_ADDR` for `mail`.
fn var(name: &str) -> String {
    let up: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{up}_ADDR")
}

/// The line of an app's `env` that refers to `name`, of `kind`.
fn env_line(kind: &str, name: &str) -> String {
    format!(
        "  env = {{ {} = {}.{name}.address }}",
        var(name),
        prefix(kind)
    )
}

/// The Grid of a stack whose instances are `ins`, whose apps (in the Map's order) are `apps`, and in which no app
/// refers to anything.
pub(super) fn empty(ins: &[(&InstanceView, &words::Instance)], apps: &[String]) -> GridEmpty {
    // What an app could refer to: everything but the apps and the tasks, as the List shows them.
    let others: Vec<(&str, &str)> = ins
        .iter()
        .map(|(v, _)| (v.name.as_str(), v.kind.as_str()))
        .filter(|(_, k)| *k != "app" && *k != "task")
        .collect();
    let names: Vec<&str> = others.iter().map(|(n, _)| *n).collect();
    match (apps, others.first()) {
        ([], None) => GridEmpty {
            title: "Nothing in this stack yet".to_owned(),
            why: format!("{WHAT} doze.hcl declares nothing yet."),
            how: "Add an app and what it uses to doze.hcl, and the Grid fills in:".to_owned(),
            example: format!(
                "{DB}app \"web\" {{\n  run = \"bun dev\"\n{}\n}}",
                env_line("container", "db")
            ),
            others: false,
        },
        ([], Some((first, kind))) => {
            let only = if names.len() == 1 {
                format!("This stack runs only {first}, which is not an app.")
            } else if names.len() == 2 {
                format!(
                    "This stack runs only {}, and neither is an app.",
                    and_list(&names)
                )
            } else {
                format!(
                    "This stack runs only {}, and none of them is an app.",
                    and_list(&names)
                )
            };
            GridEmpty {
                title: "No apps here, so no rows".to_owned(),
                why: format!("{WHAT} {only}"),
                how: "Add an app to doze.hcl that refers to one of them, and it gets a row:"
                    .to_owned(),
                example: format!(
                    "app \"web\" {{\n  run = \"bun dev\"\n{}\n}}",
                    env_line(kind, first)
                ),
                others: true,
            }
        }
        ([from, rest @ ..], _) => {
            // An app alone is shown a database to add first: the example names nothing that is not there.
            let (add, kind, to) = match (others.first(), rest.first()) {
                (Some((n, k)), _) => ("", *k, *n),
                (None, Some(a)) => ("", "app", a.as_str()),
                (None, None) => (DB, "container", "db"),
            };
            let refer = if apps.len() == 1 {
                format!("{from} refers to nothing in doze.hcl yet.")
            } else {
                format!("{} refer to nothing in doze.hcl yet.", and_list(apps))
            };
            GridEmpty {
                title: "No app refers to anything yet".to_owned(),
                why: format!("{WHAT} {refer}"),
                how: "Refer to another service in an app's env, and the Grid fills in:".to_owned(),
                example: format!(
                    "{add}app \"{from}\" {{\n  # what is there now, and:\n{}\n}}",
                    env_line(kind, to)
                ),
                others: true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use doze_control::InstanceView;
    use doze_display as words;

    use super::{apart_note, empty, var};

    fn ins(list: &[(&str, &str)]) -> Vec<(InstanceView, words::Instance)> {
        list.iter()
            .map(|(name, kind)| {
                let v = InstanceView {
                    name: (*name).to_owned(),
                    kind: (*kind).to_owned(),
                    ..InstanceView::default()
                };
                let w = words::Instance::default();
                (v, w)
            })
            .collect()
    }

    fn said(list: &[(&str, &str)], apps: &[&str]) -> super::GridEmpty {
        let owned = ins(list);
        let pairs: Vec<_> = owned.iter().map(|(v, w)| (v, w)).collect();
        let apps: Vec<String> = apps.iter().map(|a| (*a).to_owned()).collect();
        empty(&pairs, &apps)
    }

    /// A stack of containers alone (the post example): no rows, and the example refers to one of them as doze.hcl
    /// writes it.
    #[test]
    fn containers_alone_say_there_are_no_apps() {
        let e = said(&[("mail", "container"), ("push", "container")], &[]);
        assert_eq!(e.title, "No apps here, so no rows");
        assert!(
            e.why
                .ends_with("This stack runs only mail and push, and neither is an app."),
            "{}",
            e.why
        );
        assert!(
            e.example.contains("MAIL_ADDR = container.mail.address"),
            "{}",
            e.example
        );
        assert!(e.others);
    }

    /// Apps that refer to nothing are named, and the example has the first refer to what the stack has.
    #[test]
    fn apps_that_refer_to_nothing_are_named() {
        let e = said(
            &[("web", "app"), ("api", "app"), ("db", "module")],
            &["web", "api"],
        );
        assert!(
            e.why
                .ends_with("web and api refer to nothing in doze.hcl yet."),
            "{}",
            e.why
        );
        assert!(e.example.starts_with("app \"web\" {"), "{}", e.example);
        assert!(
            e.example.contains("DB_ADDR = module.db.address"),
            "{}",
            e.example
        );
        // Apps alone: one refers to the other.
        let e = said(&[("web", "app"), ("api", "app")], &["web", "api"]);
        assert!(
            e.example.contains("API_ADDR = app.api.address"),
            "{}",
            e.example
        );
        // One app alone: the database it could use is declared in the example too.
        let e = said(&[("web", "app")], &["web"]);
        assert!(e.example.starts_with("container \"db\" {"), "{}", e.example);
        assert!(
            e.example.contains("DB_ADDR = container.db.address"),
            "{}",
            e.example
        );
    }

    /// An empty stack: nothing to offer instead.
    #[test]
    fn an_empty_stack_offers_nothing_else() {
        let e = said(&[], &[]);
        assert!(!e.others);
        assert!(
            e.example
                .contains("container \"db\" {\n  image = \"postgres:18\"")
        );
        assert!(e.example.contains("container.db.address"));
    }

    #[test]
    fn the_note_names_the_apps_left_out() {
        assert_eq!(apart_note::<&str>(&[]), "");
        assert_eq!(
            apart_note(&["web"]),
            "web refers to nothing, and nothing refers to it, so it has no row."
        );
        assert_eq!(
            apart_note(&["web", "echo"]),
            "web and echo refer to nothing, and nothing refers to them, so they have no rows."
        );
    }

    /// An app that refers to a container uses it, as it uses a module: a shared column, never a task before it. An app
    /// that takes no part has no row, and nothing crossing at all is the empty Grid.
    #[test]
    fn a_container_is_shared_and_a_lone_app_is_apart() {
        let mut owned = ins(&[("web", "app"), ("echo", "app"), ("mail", "container")]);
        owned[0].0.needs = vec!["mail".to_owned()];
        let pairs: Vec<_> = owned.iter().map(|(v, w)| (v, w)).collect();
        let g = crate::overview::grid(&pairs, std::time::SystemTime::UNIX_EPOCH);
        let cols: Vec<(&str, &str)> = g.cols.iter().map(|c| (c.name.as_str(), c.kind)).collect();
        assert_eq!(cols, [("mail", "shared")]);
        let rows: Vec<&str> = g.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(rows, ["web"]);
        assert_eq!(g.apart, ["echo"]);
        assert!(g.empty.is_none());
        let tip = g.tip(0, 0).map(|t| t.reference.as_str());
        assert_eq!(tip, Some("container.mail"));

        owned[0].0.needs.clear();
        let pairs: Vec<_> = owned.iter().map(|(v, w)| (v, w)).collect();
        let g = crate::overview::grid(&pairs, std::time::SystemTime::UNIX_EPOCH);
        assert!(g.rows.is_empty() && g.apart.is_empty());
        assert!(g.empty.is_some());
    }

    #[test]
    fn a_variable_is_the_name_in_capitals() {
        assert_eq!(var("post-mail"), "POST_MAIL_ADDR");
    }
}
