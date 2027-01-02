//! What the running stacks say of the containers they own, in the engine's state as the hub gives it: which were turned
//! off, and the port of this machine each is served on.
#![cfg(unix)]
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Home, daemon, wait};
use doze_containers_client::control::Owner;
use doze_control::InstanceView;
use doze_control::fixture::Script;
use doze_desk::containers::EngineState;
use doze_desk::containers::fixtures::stack::post_mail;
use doze_desk::{EngineSource, Hub};

/// A stack `name` with containers `c0`, `c1`…, each served on a port after `port`; `c1` is turned off.
fn stack(name: &str, port: usize, blocks: usize) -> Script {
    let mut s = Script {
        hold: true,
        ..Script::default()
    };
    s.status.ok = true;
    s.status.stack = name.into();
    s.status.instances = (0..blocks)
        .map(|i| InstanceView {
            name: format!("c{i}"),
            kind: "container".into(),
            state: if i == 1 { "disabled" } else { "active" }.into(),
            disabled: i == 1,
            address: format!("127.0.0.1:{}", port + i),
            ..InstanceView::default()
        })
        .collect();
    s
}

fn container(stack: &str, block: &str) -> doze_containers_view::Container {
    let mut c = post_mail(false).unwrap();
    c.name = format!("{stack}-{block}");
    c.owner = Owner::DozeStack {
        stack: stack.into(),
        block: Some(block.into()),
    };
    c
}

#[test]
fn each_container_is_said_by_the_stack_that_owns_it() {
    let home = Home::new();
    let mut state = EngineState::default();
    let mut daemons = Vec::new();
    for (i, name) in ["post", "shop"].into_iter().enumerate() {
        let d = daemon(name, stack(name, 9_000 + 100 * i, 3)).unwrap();
        home.stack(name, &d);
        daemons.push(d);
        state
            .containers
            .extend(["c0", "c1", "c2", "gone"].map(|b| container(name, b)));
    }
    state.containers.push(container("down", "c1"));
    let mut o = home.options();
    o.engine = EngineSource::Fixed(Box::new(state));
    let hub = Hub::start(o);
    wait("both stacks are live", || {
        let live = |s: &doze_desk::StackView| s.link.is_live() && s.instances.len() == 3;
        hub.stacks().iter().filter(|s| live(s)).count() == 2
    });
    let e = hub.engine();
    assert_eq!(e.stack_off, ["post-c1", "shop-c1"]);
    let ports: Vec<_> = e.containers.iter().map(|c| c.told.port).collect();
    let of = |at: u16| [Some(at), Some(at + 1), Some(at + 2), None];
    assert_eq!(ports, [&of(9_000)[..], &of(9_100), &[None]].concat());
    let off = |name: &str| hub.stack_off(e.containers.iter().find(|c| c.name == name).unwrap());
    assert!(off("shop-c1") && !off("shop-c0") && !off("down-c1"));
}
