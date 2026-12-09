//! The few questions the Containers tab asks, as the app's own confirmations (`act::Dialog`), and the adoption
//! notice (storyboard app-05, app-14 right, moves 7). Each button's verb is one of [`VERB_DEFAULT`],
//! [`VERB_SLEEP`], [`VERB_REMOVE`], [`VERB_CLEAR`]; its targets are the containers it acts on.

use doze_containers_client::control::ContainerPhase;
use doze_containers_view::engine::{StopVerb, stop_ask};
use doze_containers_view::{container, format};

use super::state::EngineState;
use crate::act::{Button, Dialog, Fact, Kv, Span};

/// "Use Doze": point the machine's default Docker socket here (track P1 builds what it does).
pub const VERB_DEFAULT: &str = "containers-default";
/// "Stop them and sleep": `engine.stop` with the person's yes.
pub const VERB_SLEEP: &str = "containers-sleep";
/// "Remove": `container.remove` on the targets.
pub const VERB_REMOVE: &str = "containers-remove";
/// "Clear N exited": `container.remove` on each exited container.
pub const VERB_CLEAR: &str = "containers-clear";
/// "Show them": the Containers tab.
pub const VERB_SHOW: &str = "containers-show";
/// "Remove `<volume>`": `volume.remove` on the one target, after its name was typed.
pub const VERB_REMOVE_VOLUME: &str = "containers-remove-volume";

/// "Remove…" on a Volumes row: a volume is data, so its name is typed first (as a reset asks), and Cancel is the
/// default. One that a container mounts is not offered for removal: the dialog says which and closes. Nothing
/// when the engine holds no such volume.
#[must_use]
pub fn remove_volume(e: &EngineState, name: &str) -> Option<Dialog> {
    let v = e.volumes.iter().find(|v| v.name == name)?;
    let size = format::bytes(v.bytes);
    if !v.used_by.is_empty() {
        let mut d = dialog(
            "containers-volume-used",
            &format!("{name} is in use"),
            &format!(
                "{} mounts it, and it holds {size}. Remove {} first; the volume stays until then.",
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
            "The volume and the {size} in it go for good. No container mounts it now."
        ))],
        facts: vec![Fact {
            k: "deletes".to_owned(),
            spans: vec![
                Span {
                    text: name.to_owned(),
                    strong: true,
                    mono: true,
                },
                Span::plain(format!(" · {size}")),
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

fn kv(k: &str, v: impl Into<String>, mono: bool) -> Kv {
    Kv {
        k: k.to_owned(),
        v: v.into(),
        mono,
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

/// Storyboard app-14 (right): becoming the default Docker. Offered only where the default-socket rule would take
/// the socket (the Engine page's Docker card says when); reversible from the same card.
#[must_use]
pub fn default_docker() -> Dialog {
    let mut d = dialog(
        "containers-default",
        "Use Doze for every Docker tool?",
        "Your terminal already talks to Doze. Some tools (IDEs, Testcontainers, scripts) ignore that and look for \
         Docker at one fixed place. Doze can answer there too.",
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
/// Nothing when nothing would stop.
#[must_use]
pub fn sleep_engine(e: &EngineState) -> Option<Dialog> {
    let awake: Vec<String> = e
        .containers
        .iter()
        .filter(|c| container::is_awake(c))
        .map(|c| c.name.clone())
        .collect();
    if awake.is_empty() {
        return None;
    }
    let (lines, _) = stop_ask(StopVerb::Sleep, &awake);
    let said: Vec<String> = lines
        .iter()
        .map(doze_containers_view::Line::plain)
        .collect();
    Some(dialog(
        "containers-sleep",
        "Sleep the engine?",
        &said.join(" "),
        Vec::new(),
        Button::run("Stop them and sleep", VERB_SLEEP, &[]),
    ))
}

/// The label doze's stack daemon puts on each container of a `doze.hcl` stack.
const STACK_LABEL: &str = "dev.doze.stack";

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
        .filter(|c| c.request.labels.contains_key(STACK_LABEL) == of_a_stack)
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
    let mut rows = vec![kv("Removes", removes.join(", "), true)];
    if !keeps.is_empty() {
        rows.push(kv(
            "Keeps",
            format!("{} (their stacks')", keeps.join(", ")),
            true,
        ));
    }
    rows
}

/// The notice for an engine at `version`, as the engine holds things now. Finding it and taking it over is track
/// P1's; this is only what the notice says.
#[must_use]
pub fn adopted(e: &EngineState, version: &str) -> Dialog {
    let awake = e
        .containers
        .iter()
        .filter(|c| container::is_awake(c))
        .count();
    // Shared layers once: what the engine says it holds, else what each image holds alone.
    let images: u64 = e.disk.as_ref().map_or_else(
        || e.images.iter().map(|i| i.unique_bytes).sum(),
        |d| d.images_bytes,
    );
    let volumes: u64 = e.volumes.iter().map(|v| v.bytes).sum();
    let count = |n: usize, b: u64| format!("{n} · {}", format::bytes(b));
    Dialog {
        kind: "containers-adopted".to_owned(),
        needed: true,
        title: "Your containers are already here".to_owned(),
        sentence: vec![Span::plain(format!(
            "Doze found doze-containers {version} on this Mac and uses the same engine. Nothing was restarted."
        ))],
        rows: vec![
            kv(
                "Containers",
                format!("{} · {awake} awake", e.containers.len()),
                true,
            ),
            kv("Images", count(e.images.len(), images), true),
            kv("Volumes", count(e.volumes.len(), volumes), true),
            kv("docker points at", "the same socket", true),
        ],
        buttons: vec![Button::run("Show them", VERB_SHOW, &[]).primary(true)],
        foot: vec![
            "The dzc command keeps working. From now on Doze keeps the engine up to date."
                .to_owned(),
        ],
        ..Dialog::default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures::{day, day_one};

    #[test]
    fn the_default_docker_sheet_says_what_changes_and_how_to_undo_it() {
        let d = default_docker();
        assert_eq!(d.title, "Use Doze for every Docker tool?");
        let labels: Vec<&str> = d.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, ["Not now", "Use Doze"]);
        assert_eq!(d.buttons[1].verb, VERB_DEFAULT);
        assert_eq!(d.rows[0].v, "/var/run/docker.sock points at Doze");
    }

    #[test]
    fn sleeping_the_engine_names_what_it_stops_and_asks_nothing_when_nothing_runs() {
        let d = sleep_engine(&day()).unwrap();
        assert!(
            d.sentence[0].text.starts_with("4 containers are awake: "),
            "{:?}",
            d.sentence
        );
        assert!(d.sentence[0].text.contains("Volumes and images stay."));
        assert_eq!(d.buttons[1].label, "Stop them and sleep");
        assert_eq!(sleep_engine(&day_one()), None);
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
        let stack = |c: &mut doze_containers_client::control::ContainerView, s: &str| {
            c.phase = ContainerPhase::Exited;
            c.stack = Some(s.into());
            c.request.labels.insert(STACK_LABEL.into(), s.into());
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

    #[test]
    fn the_adoption_notice_counts_what_the_engine_holds() {
        let a = adopted(&day(), "0.1.0");
        assert_eq!(a.rows[0].v, "5 · 4 awake");
        assert!(
            a.rows[1].v.starts_with("7 · ") && a.rows[1].v.ends_with(" GB"),
            "{:?}",
            a.rows[1]
        );
        assert!(a.sentence[0].text.contains("doze-containers 0.1.0"));
        assert_eq!(a.buttons[0].verb, VERB_SHOW);
    }
}
