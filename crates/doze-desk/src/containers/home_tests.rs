#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day, evening};
use crate::library::{Hints, library};
use crate::{StackKey, StackView};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

fn market() -> StackView {
    let mut st = StackView::new(StackKey::new("/Users/you/code/market"));
    st.name = "market".into();
    st.dir = "/Users/you/code/market".into();
    st.running = true;
    st.link.conn = crate::Conn::Live;
    st.instances = Arc::new(
        serde_json::from_value(serde_json::json!([
            {"name": "postgres", "kind": "module", "state": "active", "ram": 84u64 << 20},
            {"name": "redis", "kind": "module", "state": "idle"},
            {"name": "storefront", "kind": "app", "state": "active", "ram": 96u64 << 20},
            {"name": "mail", "kind": "service", "state": "idle"},
            {"name": "migrate", "kind": "task", "state": "reaped"},
        ]))
        .unwrap(),
    );
    st
}

fn lib(stacks: &[StackView], e: &EngineState) -> Library {
    let now = UNIX_EPOCH + Duration::from_millis(NOW);
    let mut lib = library(stacks, &|_| None, Hints::default(), now);
    fill(&mut lib, e, NOW);
    lib
}

/// Storyboard app-01.
#[test]
fn home_lists_containers_as_peers_of_stacks_and_says_what_each_is_made_of() {
    let lib = lib(&[market()], &day());
    assert_eq!(lib.first, Section::Stacks);
    assert_eq!(
        lib.stacks[0].made,
        "2 modules · 1 app · 1 service · 1 container"
    );
    assert_eq!(
        lib.containers_counts,
        "4 containers outside stacks · 3 awake"
    );
    assert_eq!(lib.containers_quiet, "");
    let rows: Vec<String> = lib
        .containers
        .iter()
        .map(|r| {
            let fig: String = r.fig.iter().map(|b| b.text.as_str()).collect();
            let (addr, more) = (&r.addresses[0].text, r.more);
            format!(
                "{} | {} | {fig} | {} | {} | {addr} +{more} | {} | {}",
                r.name, r.dir, r.sub, r.made, r.when, r.dot
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            "blog | compose · ~/code/blog | 2 awake · 1 asleep | 178 MB | 3 containers | web.blog.containers.doze:3000 +2 | up 41m | g",
            "happy_kare | on its own | awake | 9 MB | nginx | happy-kare.containers.doze +0 | up 2m | g",
        ]
    );
    assert_eq!(lib.containers[0].fig[0].tone, "ok");
    let engine = lib.engine.unwrap();
    assert_eq!(
        (engine.dot, engine.text.as_str()),
        (
            "g",
            "containers engine awake 41m · 1.1 GB · sleeps when idle"
        )
    );
    // 180 MB of the stack's instances and the VM's 1.1 GB.
    assert_eq!(lib.total, "1.3 GB");
}

/// Storyboard app-03 and app-04.
#[test]
fn the_unused_side_is_one_quiet_line_and_the_used_side_comes_first() {
    let only_stacks = lib(&[market()], &EngineState::default());
    assert!(only_stacks.containers.is_empty() && only_stacks.engine.is_none());
    assert_eq!(
        only_stacks.containers_quiet,
        "none yet · the engine sleeps until you run one"
    );
    assert_eq!(only_stacks.stacks[0].made, "2 modules · 1 app · 1 service");
    assert_eq!(only_stacks.total, "180 MB");
    let only_containers = lib(&[], &evening());
    assert_eq!(only_containers.first, Section::Containers);
    assert_eq!(only_containers.counts, "no stacks yet");
    let blog = &only_containers.containers[0];
    assert_eq!(blog.fig[0].text, "asleep · wakes on use");
    assert_eq!(
        (blog.sub.as_str(), blog.dot),
        ("0 MB now · 242 MB last time", "z")
    );
    assert!(
        !blog.addresses[0].up,
        "an address of something asleep is held, not up"
    );
    let engine = only_containers.engine.unwrap();
    assert_eq!(
        (engine.dot, engine.text.as_str()),
        (
            "z",
            "containers engine asleep 5h · 7.9 MB · wakes in about 0.4 s"
        )
    );
    // The same bytes as the machine line says them.
    assert_eq!(only_containers.total, "7.9 MB");
    // Late evening: a stack that is up with everything in it asleep counts as the containers do.
    let mut asleep = market();
    asleep.instances = Arc::new(
        serde_json::from_value(serde_json::json!([
            {"name": "postgres", "kind": "module", "state": "reaped"},
            {"name": "storefront", "kind": "app", "state": "reaped"},
        ]))
        .unwrap(),
    );
    assert_eq!(lib(&[market()], &evening()).counts, "1 stack · 1 up");
    assert_eq!(lib(&[asleep], &evening()).counts, "1 stack · none awake");
}

/// Storyboard app-02: two equal cards and nothing above them that speaks of a stack alone.
#[test]
fn day_one_has_no_stack_only_steps_and_they_come_back_with_a_stack() {
    let now = UNIX_EPOCH + Duration::from_millis(NOW);
    assert_eq!(
        library(&[], &|_| None, Hints::default(), now).steps.len(),
        3
    );
    let day_one = lib(&[], &crate::containers::fixtures::day_one());
    assert!(day_one.steps.is_empty());
    assert!(day_one.containers_day_one.contains("costs 7.9 MB"));
    assert!(
        lib(&[], &day()).steps.is_empty(),
        "a person who only runs containers is not told to open a project"
    );
    let mut stopped = market();
    stopped.running = false;
    assert_eq!(
        lib(&[stopped], &crate::containers::fixtures::day_one())
            .steps
            .len(),
        3
    );
}

#[test]
fn made_of_counts_kinds_and_leaves_tasks_out() {
    use words::Kind;
    assert_eq!(made_of([Kind::Module, Kind::Task].iter(), 0), "1 module");
    assert_eq!(made_of([].iter(), 0), "");
    // The storyboard's market: a stack's own containers are counted as such.
    let market = [
        Kind::Module,
        Kind::App,
        Kind::App,
        Kind::Service,
        Kind::Container,
    ];
    assert_eq!(
        made_of(market.iter(), 0),
        "1 module · 2 apps · 1 service · 1 container"
    );
}
