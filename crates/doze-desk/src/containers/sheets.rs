//! The few questions the Containers tab asks, as the app's own confirmations (`act::Dialog`), and the adoption
//! notice. Each button's verb is one of [`VERB_DEFAULT`],
//! [`VERB_SLEEP`], [`VERB_REMOVE`], [`VERB_TURN_OFF`], [`VERB_CLEAR`]; its targets are the containers it acts on.

use doze_containers_client::control::ContainerPhase;
use doze_containers_view::docker::Pointed;
use doze_containers_view::engine::{StopVerb, stop_ask};
use doze_containers_view::{container, default, format, volumes};

use super::state::EngineState;
use crate::act::{Button, Dialog, Fact, Kv, Mark, Span, first_start};

/// "Use Doze": point the machine's default Docker socket here (`doze containers default`, behind the password).
pub const VERB_DEFAULT: &str = "containers-default";
/// "Stop them and sleep": `engine.stop` with the person's yes.
pub const VERB_SLEEP: &str = "containers-sleep";
/// "Remove": `container.remove` on the targets, behind the Undo bar (a stack's container's Remove…:
/// `remove::stack_remove`).
pub const VERB_REMOVE: &str = "containers-remove";
/// "Turn off": a doze stack's container out of its stack's run, asked of the stack's daemon (`doze off <block>`).
pub const VERB_TURN_OFF: &str = "containers-turn-off";
/// "Clear N exited": `container.remove` on each exited container.
pub const VERB_CLEAR: &str = "containers-clear";
/// "Show them": the Containers tab.
pub const VERB_SHOW: &str = "containers-show";
/// "Remove `<volume>`": `volume.remove` on the one target, after its name was typed.
pub const VERB_REMOVE_VOLUME: &str = "containers-remove-volume";

/// Whether the yes `verb` acts on what the engine held as the question was put: another engine is not asked it
/// (`super::state::EngineState::still`).
#[must_use]
pub fn asks_the_engine(verb: &str) -> bool {
    [
        VERB_SLEEP,
        VERB_REMOVE,
        VERB_TURN_OFF,
        VERB_CLEAR,
        VERB_REMOVE_VOLUME,
    ]
    .contains(&verb)
}

/// "Remove…" on a Volumes row: a volume is data, so its name is typed first (as a reset asks), and Cancel is the
/// default. One that a container mounts is not offered for removal: the dialog says which and closes. Nothing
/// when the engine holds no such volume.
#[must_use]
pub fn remove_volume(e: &EngineState, name: &str) -> Option<Dialog> {
    let v = e.volumes.iter().find(|v| v.name == name)?;
    // One that was not measured may hold data: it is not said to be empty.
    let holds = volumes::holds(v);
    if !v.used_by.is_empty() {
        let mut d = dialog(
            "containers-volume-used",
            &format!("{name} is in use"),
            &format!(
                "{} mounts it, and it {holds}. Remove {} first; the volume stays until then.",
                v.used_by.join(", "),
                if v.used_by.len() == 1 { "it" } else { "them" }
            ),
            Vec::new(),
            Button::cancel(),
        );
        d.buttons = vec![Button {
            label: "Close".to_owned(),
            ..Button::cancel()
        }];
        d.default = 0;
        return Some(d);
    }
    Some(Dialog {
        kind: "containers-volume".to_owned(),
        needed: true,
        danger: true,
        title: format!("Remove {name}? This deletes data"),
        sentence: vec![Span::plain(format!(
            "The volume {holds}, which goes for good with it. No container mounts it now."
        ))],
        facts: vec![Fact {
            k: "deletes".to_owned(),
            spans: vec![
                Span {
                    text: name.to_owned(),
                    strong: true,
                    mono: true,
                },
                Span::plain(format!(" · {}", volumes::held([v.bytes]))),
            ],
            tone: "text".to_owned(),
        }],
        type_name: name.to_owned(),
        buttons: vec![
            Button {
                danger: true,
                ..Button::run(format!("Remove {name}"), VERB_REMOVE_VOLUME, &[name])
            },
            Button::cancel(),
        ],
        default: 1,
        foot: vec![format!("From a terminal: docker volume rm {name}")],
        ..Dialog::default()
    })
}

pub(super) fn kv(k: &str, v: impl Into<String>, mono: bool) -> Kv {
    Kv {
        k: k.to_owned(),
        v: v.into(),
        mono,
        mark: Mark::None,
    }
}

fn dialog(kind: &str, title: &str, sentence: &str, rows: Vec<Kv>, yes: Button) -> Dialog {
    Dialog {
        kind: kind.to_owned(),
        needed: true,
        title: title.to_owned(),
        sentence: vec![Span::plain(sentence)],
        rows,
        buttons: vec![Button::cancel(), yes.primary(true)],
        default: 1,
        ..Dialog::default()
    }
}

/// Becoming the default Docker. Offered only where the default-socket rule would take
/// the socket (the Engine page's Docker card says when); reversible from the same card. `pointed`: how a `docker`
/// typed in a terminal reaches this engine, so the first sentence is true (nothing known: it claims nothing).
#[must_use]
pub fn default_docker(pointed: Option<Pointed>) -> Dialog {
    let mut d = dialog(
        "containers-default",
        "Use Doze for every Docker tool?",
        default::sheet_sentence(pointed.unwrap_or(Pointed::No)),
        vec![
            kv("Changes", "/var/run/docker.sock points at Doze", false),
            kv("Needs", "your password, once", false),
            kv("Undo", "Containers › Engine › Docker, any time", false),
        ],
        Button::run("Use Doze", VERB_DEFAULT, &[]),
    );
    if let Some(no) = d.buttons.first_mut() {
        no.label = "Not now".to_owned();
    }
    d
}

/// Moves 7: sleeping the engine while containers run names what it stops, because stopping is not pausing.
/// Nothing when nothing would stop. `first`: whose first start it cuts ([`first_start::cut_by_the_engine`]).
#[must_use]
pub fn sleep_engine(e: &EngineState, first: Vec<String>) -> Option<Dialog> {
    let awake: Vec<String> = e
        .containers
        .iter()
        .filter(|c| container::is_awake(c))
        .map(|c| c.name.clone())
        .collect();
    if awake.is_empty() && first.is_empty() {
        return None;
    }
    let (lines, _) = stop_ask(StopVerb::Sleep, &awake);
    let said: Vec<String> = lines
        .iter()
        .map(doze_containers_view::Line::plain)
        .collect();
    let d = dialog(
        "containers-sleep",
        "Sleep the engine?",
        &said.join(" "),
        Vec::new(),
        Button::run("Stop them and sleep", VERB_SLEEP, &[]),
    );
    Some(first_start::told(d, first))
}

/// The label doze's stack daemon puts on each container of a `doze.hcl` stack.
/// The stopped containers "Clear" may remove, by name: exited or made, and none of a doze stack's. A stack owns its
/// containers (it makes each once, keeps its data beside it and wakes it), so a clean-up never takes one; removing
/// one by name still can (2026-12-09: Clear removed shop's and post's stopped containers as leftovers).
#[must_use]
pub fn exited(e: &EngineState) -> Vec<String> {
    stopped(e, false)
}

/// The stopped containers of a stack, or (`false`) of none, by name.
fn stopped(e: &EngineState, of_a_stack: bool) -> Vec<String> {
    e.containers
        .iter()
        .filter(|c| matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created))
        .filter(|c| c.owner.stack().is_some() == of_a_stack)
        .map(|c| c.name.clone())
        .collect()
}

/// "Clear N exited" in the list's head: its label, only when there is something to clear.
#[must_use]
pub fn clear_label(e: &EngineState) -> Option<String> {
    let n = exited(e).len();
    (n > 0).then(|| format!("Clear {n} exited"))
}

/// The confirmation of "Clear N exited", listing them. Their volumes stay.
#[must_use]
pub fn clear_exited(e: &EngineState) -> Option<Dialog> {
    let names = exited(e);
    let label = clear_label(e)?;
    let targets: Vec<&str> = names.iter().map(String::as_str).collect();
    Some(dialog(
        "containers-clear",
        &format!(
            "Remove {}?",
            format::count(names.len(), "exited container", "exited containers")
        ),
        "They are stopped and nothing wakes them. Their volumes and images stay.",
        clear_rows(&names, &stopped(e, true)),
        Button::run(label, VERB_CLEAR, &targets),
    ))
}

/// What Clear removes, by name, and the stacks' stopped containers it leaves, so that neither is a surprise.
fn clear_rows(removes: &[String], keeps: &[String]) -> Vec<Kv> {
    let mut rows = vec![kv("Removes", removes.join(", "), true).marked(Mark::Ends)];
    if !keeps.is_empty() {
        let kept = format!("{} (their stacks')", keeps.join(", "));
        rows.push(kv("Keeps", kept, true).marked(Mark::Kept));
    }
    rows
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::{day, day_one};

    #[test]
    fn the_default_docker_sheet_says_what_changes_and_how_to_undo_it() {
        let d = default_docker(Some(Pointed::Context));
        assert_eq!(d.title, "Use Doze for every Docker tool?");
        let labels: Vec<&str> = d.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["Not now", "Use Doze"]);
        assert_eq!(d.buttons[1].verb, VERB_DEFAULT);
        assert_eq!(d.rows[0].v, "/var/run/docker.sock points at Doze");
        assert!(
            d.sentence[0]
                .text
                .starts_with("Your terminal already talks to Doze.")
        );
        // Not pointed here (or not known): the sheet does not claim the terminal talks to Doze.
        for p in [Some(Pointed::No), None] {
            let d = default_docker(p);
            assert!(!d.sentence[0].text.contains("already talks"), "{p:?}");
        }
    }

    #[test]
    fn sleeping_the_engine_names_what_it_stops_and_asks_nothing_when_nothing_runs() {
        let d = sleep_engine(&day(), Vec::new()).unwrap();
        assert!(
            d.sentence[0].text.starts_with("4 containers are awake: "),
            "{:?}",
            d.sentence
        );
        assert!(d.sentence[0].text.contains("Volumes and images stay."));
        assert_eq!(d.buttons[1].label, "Stop them and sleep");
        assert_eq!(sleep_engine(&day_one(), Vec::new()), None);
    }

    #[test]
    fn clear_is_offered_only_when_something_exited_and_lists_them() {
        let mut e = day();
        assert_eq!(clear_label(&e), None);
        assert_eq!(clear_exited(&e), None);
        e.containers[0].phase = ContainerPhase::Exited;
        let d = clear_exited(&e).unwrap();
        assert_eq!(clear_label(&e).as_deref(), Some("Clear 1 exited"));
        assert_eq!(d.buttons[1].targets, [e.containers[0].name.clone()]);
        assert_eq!(d.rows[0].v, e.containers[0].name);
    }

    /// The incident of 2026-12-09: a stack's stopped containers were offered as leftovers and removed.
    #[test]
    fn clear_never_offers_a_stack_container_and_says_it_keeps_them() {
        let mut e = day();
        let stack = |c: &mut doze_containers_view::Container, s: &str| {
            c.phase = ContainerPhase::Exited;
            c.stack = Some(s.into());
            c.request
                .labels
                .insert(doze_containers_view::labels::STACK.into(), s.into());
            c.owner = doze_containers_client::control::Owner::of(&c.request.labels);
        };
        stack(&mut e.containers[1], "post");
        assert_eq!(
            clear_label(&e),
            None,
            "only a stack's are stopped: nothing to clear"
        );
        assert_eq!(clear_exited(&e), None);
        e.containers[0].phase = ContainerPhase::Exited;
        let d = clear_exited(&e).unwrap();
        assert_eq!(clear_label(&e).as_deref(), Some("Clear 1 exited"));
        assert_eq!(d.buttons[1].targets, [e.containers[0].name.clone()]);
        assert_eq!(d.rows[0].v, e.containers[0].name);
        assert_eq!(d.rows[1].k, "Keeps");
        assert_eq!(
            d.rows[1].v,
            format!("{} (their stacks')", e.containers[1].name)
        );
    }

    #[test]
    fn removing_a_volume_asks_for_its_name_and_one_in_use_is_not_offered() {
        let e = day();
        let d = remove_volume(&e, "scratch").unwrap();
        assert_eq!(d.type_name, "scratch");
        assert_eq!(d.title, "Remove scratch? This deletes data");
        assert_eq!(d.foot, ["From a terminal: docker volume rm scratch"]);
        assert!(d.danger);
        assert_eq!(d.default, 1, "Cancel is the default");
        assert_eq!(d.buttons[0].verb, VERB_REMOVE_VOLUME);
        assert_eq!(d.buttons[0].targets, ["scratch"]);
        assert_eq!(d.facts[0].k, "deletes");
        assert_eq!(d.facts[0].spans[1].text, " · 12 MB");
        let used = remove_volume(&e, "blog_pgdata").unwrap();
        assert!(used.type_name.is_empty());
        assert_eq!(used.title, "blog_pgdata is in use");
        assert!(
            used.sentence[0]
                .text
                .starts_with("blog-db-1 mounts it, and it holds 2.0 GB.")
        );
        assert!(
            used.buttons.iter().all(|b| b.verb.is_empty()),
            "nothing to run"
        );
        assert_eq!(remove_volume(&e, "nope"), None);
    }
}
