//! A Compose project or a doze stack as one screen of the live view: its services, its file, and their logs
//! together. It says who is in the group and what each service is called, which file the group was brought up from
//! and why that file may not be shown, what is done to all of its members at once, and how a line of the merged log
//! reads.
//!
//! Nothing here is new to the engine: a group's members are started, put to sleep and stopped one by one, by the
//! calls a single container's keys make, in the order Compose would ([`crate::compose`]); a doze stack's are asked
//! of its stack's daemon ([`crate::stack`]).

use super::Key;
use crate::compose;
use crate::container::GroupKind;
use crate::format::{bytes, count, tilde};
use crate::labels::{COMPOSE_DIR, COMPOSE_FILES, PORT};
use crate::list::switch_on;
use crate::text::{Line, middle};
use crate::verbs::stack_of;
use doze_containers_proto::control::{ContainerPhase, ContainerView};

/// What the screen's parts are called, in their frames and headings.
pub const SERVICES: &str = "Services";
/// The file's part, when the group names none.
pub const FILE: &str = "File";
/// The merged log's part.
pub const LOGS: &str = "Logs";

/// The titles over the services.
pub const TITLES: [&str; 4] = ["SERVICE", "STATE", "MEM", "ADDRESS"];

/// The longest a service's name is in front of a line of the merged log: a longer one is cut in the middle.
pub const NAMED: usize = 16;

/// What a member is called on this screen: its Compose service, or its block in the stack's `doze.hcl`.
#[must_use]
pub fn service(c: &ContainerView) -> String {
    match stack_of(c) {
        Some((_, block)) => block,
        None => compose::service(c).to_owned(),
    }
}

/// The group's members among `all`.
#[must_use]
pub fn members<'a>(kind: &GroupKind, all: &'a [ContainerView]) -> Vec<&'a ContainerView> {
    all.iter().filter(|c| GroupKind::of(c) == *kind).collect()
}

/// At the right of the first line: `2 of 3 awake`.
#[must_use]
pub fn summary(members: &[&ContainerView]) -> String {
    compose::awake_of(members)
}

/// What the group is, in a sentence: `A Compose project of 3 services.`
#[must_use]
pub fn about(kind: &GroupKind, members: usize) -> String {
    match kind {
        GroupKind::Stack(_) => format!(
            "A doze stack of {}.",
            count(members, "container", "containers")
        ),
        _ => format!(
            "A Compose project of {}.",
            count(members, "service", "services")
        ),
    }
}

/// What ⏎ on the group's heading opens, said in the panel beside the list.
pub const OPENS: &str = "⏎ opens it: its services, its file and their logs together";

/// The file a group was brought up from, as far as its containers say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A Compose project's files, absolute, in the order Compose was given them: read from this machine's disk.
    Compose(Vec<String>),
    /// Nothing can be read: why, as lines.
    Unknown(Vec<Line>),
}

/// The file of the group `kind`, from what its members' labels say. A Compose project names its files on every
/// container; a doze stack's `doze.hcl` is known to its stack's daemon and not to the engine, so what the engine
/// does know (each container's block and port) is said instead.
#[must_use]
pub fn source(kind: &GroupKind, members: &[&ContainerView]) -> Source {
    let label = |key: &str| {
        let found = members.iter().find_map(|c| c.request.labels.get(key));
        found.map(String::as_str).filter(|v| !v.trim().is_empty())
    };
    if let GroupKind::Stack(stack) = kind {
        return Source::Unknown(stack_known(stack, members));
    }
    let dir = label(COMPOSE_DIR);
    let files: Vec<String> = label(COMPOSE_FILES)
        .map(|files| {
            let each = files.split(',').map(str::trim).filter(|f| !f.is_empty());
            // Compose writes whole paths; one that is not is taken from the folder the project was brought up in.
            each.map(|f| match dir {
                Some(dir) if !f.starts_with('/') => format!("{}/{f}", dir.trim_end_matches('/')),
                _ => f.to_owned(),
            })
            .collect()
        })
        .unwrap_or_default();
    if !files.is_empty() {
        return Source::Compose(files);
    }
    let mut lines = vec![
        Line::of("Its containers do not name the project's file, so there is none to show."),
        Line::new().dim(format!("(the label {COMPOSE_FILES} is not set)")),
    ];
    if let Some(dir) = dir {
        lines.push(Line::new());
        lines.push(Line::of("It was brought up in ").cool(dir.to_owned()));
    }
    Source::Unknown(lines)
}

/// What the engine knows of a doze stack's file: nothing of the file itself, and each container's block and port.
fn stack_known(stack: &str, members: &[&ContainerView]) -> Vec<Line> {
    let mut lines = vec![
        Line::of(format!(
            "{stack} is a doze stack: its file is the doze.hcl its stack was started from."
        )),
        Line::of("The engine is not told where that file is, so it is not shown here."),
        Line::new(),
        Line::new().dim("What each container's labels say:"),
    ];
    for c in members {
        let block = stack_of(c).map_or_else(|| c.name.clone(), |(_, block)| block);
        let port = c.request.labels.get(PORT);
        let port = port.map(|p| format!(", port {p}")).unwrap_or_default();
        lines.push(
            Line::of("  block ")
                .bright(block)
                .text(format!(" → {}{port}", c.name)),
        );
    }
    lines
}

/// The file's name in its part's heading, and its path as a person would type it.
#[must_use]
pub fn file_heading(path: &str, home: Option<&str>, (at, of): (usize, usize)) -> (String, String) {
    let name = crate::files::base(path).to_owned();
    let shown = tilde(path, home);
    if of > 1 {
        (name, format!("{shown} · file {} of {of}", at + 1))
    } else {
        (name, shown)
    }
}

/// A file of this machine that could not be read: the path its containers name, the system's words, and why the
/// path may be stale.
#[must_use]
pub fn not_readable(path: &str, why: &str) -> Vec<Line> {
    vec![
        Line::of(format!("{path} could not be read: {why}")),
        Line::new(),
        Line::new().dim(
            "The path is the one Compose wrote on the containers when it brought the project up: the file may have \
             moved or gone since.",
        ),
    ]
}

/// The most of a file the screen reads and shows.
pub const FILE_MOST: u64 = 1024 * 1024;

/// A file larger than the screen reads.
#[must_use]
pub fn too_big(size: u64) -> String {
    format!(
        "it is {}, larger than the {} shown here",
        bytes(size),
        bytes(FILE_MOST)
    )
}

/// One line of the merged log as it is kept: the time the engine stamped it with, the service that wrote it in a
/// column `width` wide, then the line. A line the engine did not stamp has no time, and stands as it came.
#[must_use]
pub fn merged(stamp: Option<&str>, service: &str, width: usize, text: &str) -> String {
    let service = middle(service, width);
    match stamp {
        Some(stamp) => format!("{stamp} {service:<width$} │ {text}"),
        None => format!("{service:<width$} │ {text}"),
    }
}

/// The members that have written nothing kept, under the merged log: `no lines from db, cache`.
#[must_use]
pub fn quiet(services: &[String]) -> Option<String> {
    const LISTED: usize = 3;
    if services.is_empty() {
        return None;
    }
    let shown: Vec<String> = services
        .iter()
        .take(LISTED)
        .map(|s| middle(s, 20))
        .collect();
    let mut said = format!("no lines from {}", shown.join(", "));
    if services.len() > LISTED {
        said.push_str(&format!(" and {} more", services.len() - LISTED));
    }
    Some(said)
}

/// How the merged log stands, at the right of its heading: `following · 1,204 lines kept`; with a search, how many
/// of them it leaves.
#[must_use]
pub fn log_state(following: bool, kept: usize, found: Option<usize>) -> String {
    let lines =
        count(kept, "line", "lines").replacen(&kept.to_string(), &crate::logs::thousands(kept), 1);
    let follow = if following {
        "following"
    } else {
        "not following"
    };
    match found {
        Some(n) => format!("{follow} · {} of {lines}", crate::logs::thousands(n)),
        None => format!("{follow} · {lines} kept"),
    }
}

/// Said under the merged log's heading: reading it wakes nothing.
pub const READING_WAKES_NOTHING: &str = "reading wakes nothing";

/// What `a` does to the group: the stopped members are started in the order they wait for each other; when none
/// is stopped, the sleeping ones are woken. `None` when every member is awake.
#[must_use]
pub fn up<'a>(members: &[&'a ContainerView]) -> Option<(&'static str, Vec<&'a ContainerView>)> {
    let stopped = compose::to_start(members);
    if !stopped.is_empty() {
        return Some(("start all", stopped));
    }
    let asleep: Vec<&ContainerView> = compose::start_order(members)
        .into_iter()
        .filter(|c| c.phase == ContainerPhase::Asleep)
        .collect();
    (!asleep.is_empty()).then_some(("wake all", asleep))
}

/// What `z` puts to sleep: the awake members a connection would wake again; and the awake ones it leaves, each
/// with why ([`crate::page::sleep_refused`]).
#[must_use]
pub fn to_sleep<'a>(
    members: &[&'a ContainerView],
    fronted: bool,
) -> (
    Vec<&'a ContainerView>,
    Vec<(&'a ContainerView, &'static str)>,
) {
    let awake = members
        .iter()
        .copied()
        .filter(|c| matches!(c.phase, ContainerPhase::Running | ContainerPhase::Dozing));
    let (mut sleeps, mut stays) = (Vec::new(), Vec::new());
    for c in awake {
        match crate::page::sleep_refused(c, fronted) {
            None => sleeps.push(c),
            Some(why) => stays.push((c, why)),
        }
    }
    (sleeps, stays)
}

/// What `x` stops: every member that is not stopped already, dependants first.
#[must_use]
pub fn to_stop<'a>(members: &[&'a ContainerView]) -> Vec<&'a ContainerView> {
    compose::to_stop(members)
}

/// What `x` is called: a doze stack's containers are turned off by their stack, others are stopped.
#[must_use]
pub fn stop_word(kind: &GroupKind) -> &'static str {
    match kind {
        GroupKind::Stack(_) => "turn off all",
        _ => "stop all",
    }
}

/// What `a` did: `starting 2 of shop, each after the ones it waits for`.
#[must_use]
pub fn going_up(word: &str, n: usize, group: &str) -> String {
    if word == "start all" {
        format!("starting {n} of {group}, each after the ones it waits for")
    } else {
        format!("waking {n} of {group}")
    }
}

/// What `z` did, with the first member it left awake and why: `sleeping 2 of shop: a connection wakes each · worker
/// has no address, …`.
#[must_use]
pub fn going_to_sleep(n: usize, group: &str, stays: &[(&ContainerView, &'static str)]) -> String {
    let mut said = format!("sleeping {n} of {group}: a connection wakes each");
    if let Some((c, why)) = stays.first() {
        said.push_str(&format!(" · {} {why}", middle(&c.name, 24)));
    }
    if stays.len() > 1 {
        said.push_str(&format!(" (and {} more stay awake)", stays.len() - 1));
    }
    said
}

/// A key that found no member to act on.
#[must_use]
pub fn nothing_to(word: &str, group: &str) -> String {
    match word {
        "up" => format!("every one of {group} is awake already"),
        "sleep" => format!("none of {group} is awake"),
        _ => format!("every one of {group} is stopped already"),
    }
}

/// The question before every member is stopped: who they are and what it means, and under it the two keys.
#[must_use]
pub fn stop_question(kind: &GroupKind, names: &[String]) -> (Line, Line) {
    const LISTED: usize = 3;
    let mut listed: Vec<String> = names.iter().take(LISTED).map(|n| middle(n, 22)).collect();
    if names.len() > LISTED {
        listed.push(format!("and {} more", names.len() - LISTED));
    }
    let (verb, after, key) = match kind {
        GroupKind::Stack(_) => (
            "Turn off",
            "Nothing wakes them until they are turned on.",
            "turn them off",
        ),
        _ => ("Stop", "Nothing wakes them after.", "stop them"),
    };
    let said = format!(
        " {verb} all {} of {}: {}? {after}",
        names.len(),
        kind.label(),
        listed.join(", ")
    );
    let keys = Line::of("   ")
        .bright("y")
        .text(format!(" {key}    "))
        .bright("n")
        .text(" no");
    (Line::of(said), keys)
}

/// The part of the screen the keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    /// The services.
    #[default]
    Services,
    /// The group's file.
    File,
    /// The merged log.
    Logs,
}

/// What the keys under the services depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offers {
    /// What `a` would do (`start all`, `wake all`), when it would do anything.
    pub up: Option<&'static str>,
    /// `z` would put something to sleep.
    pub sleep: bool,
    /// What `x` is called, when it would stop anything.
    pub stop: Option<&'static str>,
    /// The group names more than one file.
    pub files: usize,
    /// The engine answers: nothing is asked of one that does not.
    pub answering: bool,
}

/// The keys under the services and under the file. The merged log has a log's own keys ([`crate::logs::legend`]).
#[must_use]
pub fn legend(part: Part, o: &Offers) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = Vec::new();
    match part {
        Part::Services => {
            keys.push(key("⏎", "details"));
            if o.answering {
                keys.extend(o.up.map(|word| key("a", word)));
                if o.sleep {
                    keys.push(key("z", "sleep all"));
                }
                keys.extend(o.stop.map(|word| key("x", word)));
            }
            keys.push(key("f", "file"));
            keys.push(key("l", "logs"));
            keys.push(key("esc", "back"));
        }
        Part::File => {
            if o.files > 1 {
                keys.push(key("f", "next file"));
            }
            keys.push(key("g G", "top bottom"));
            keys.push(key("l", "logs"));
            keys.push(key("esc", "services"));
        }
        Part::Logs => {}
    }
    keys
}

/// The keys while a group's heading is selected in the list.
#[must_use]
pub fn heading_legend(kind: &GroupKind) -> Vec<Key> {
    let key = |key, does: String| Key { key, does };
    vec![
        key("⏎", format!("open {}", middle(kind.label(), 28))),
        key("/", "filter".to_owned()),
        key(":", "go to".to_owned()),
        key("?", "keys".to_owned()),
        key("q", "quit".to_owned()),
    ]
}

/// Said to a key that acts on a container while a group's heading is selected.
#[must_use]
pub fn on_heading(kind: &GroupKind) -> String {
    format!(
        "{} is selected, not a container: ⏎ opens it, ↓ goes to its containers",
        kind.tag().unwrap_or_else(|| kind.label().to_owned())
    )
}

/// The screen of a group whose last container has gone.
pub const GONE: &str = "That group has no containers any more.";

/// Whether any member of the group is not stopped: what `x` needs.
#[must_use]
pub fn any_on(members: &[&ContainerView]) -> bool {
    members.iter().any(|c| switch_on(c))
}

#[cfg(test)]
#[path = "top_stack_tests.rs"]
mod tests;
