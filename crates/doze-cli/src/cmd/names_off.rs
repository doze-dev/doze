//! What is said to whoever takes doze's names off the machine while stacks run: each app that was started with one, and
//! what to run. Nothing is started again for it.

use doze_control::Snapshot;
use std::path::Path;
use std::time::Duration;

/// How long a stack's daemon is given to say what it runs.
const ASK_FOR: Duration = Duration::from_secs(2);

/// A line for each app of the stacks that run under `home`.
pub(crate) fn lines(home: &Path) -> Vec<String> {
    doze_projects::running(home)
        .into_iter()
        .filter_map(|r| {
            doze_control::Client::socket(r.socket)
                .named("cli")
                .with_timeout(Some(ASK_FOR))
                .dial()
                .and_then(|c| c.snapshot())
                .ok()
        })
        .flat_map(|snap| of(&snap))
        .collect()
}

/// A line for each app of one stack.
fn of(snap: &Snapshot) -> Vec<String> {
    let shared = doze_control::given::of_shared(&snap.instances);
    let given = |v: &doze_control::InstanceView| {
        let said = doze_control::given::said(&v.given_names, &shared)?;
        Some(format!("{}'s {}: {said}", snap.stack, v.name))
    };
    // A task has ended, and asks for its environment again when it runs.
    let apps = snap
        .instances
        .iter()
        .filter(|v| !v.disabled && v.kind != "task");
    apps.filter_map(given).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_control::InstanceView;

    #[test]
    fn each_app_that_was_given_a_name_has_a_line_with_what_to_run() {
        let app = |name: &str, given: &[&str], disabled| InstanceView {
            name: name.into(),
            given_names: given.iter().map(|g| (*g).to_owned()).collect(),
            disabled,
            ..InstanceView::default()
        };
        let snap = Snapshot {
            stack: "shop".into(),
            instances: vec![
                app("api", &["db.shared.doze"], false),
                app("web", &[], false),
                app("old", &["db.shared.doze"], true),
                InstanceView {
                    kind: "task".into(),
                    ..app("migrate", &["db.shared.doze"], false)
                },
            ],
            ..Snapshot::default()
        };
        assert_eq!(
            of(&snap),
            [
                "shop's api: it was given db.shared.doze, and .doze names lead nowhere on this machine now: doze up gives it a port instead"
            ]
        );
    }
}
