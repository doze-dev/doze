//! A doze stack's container beside the made-up machine's day: `post-mail`, the mail catcher of a stack `post` (its block
//! `mail`), as a stack made today labels it. Its page offers Sleep now and Wake, asked of its stack's daemon
//! (`doze-app shot --engine post`, `post-asleep`).

use super::{MB, MIN, NOW, day, digest, read};
use crate::containers::state::EngineState;
use doze_containers_client::control::{ContainerPhase, ContainerView};
use doze_containers_view::Container;
use serde_json::json;

/// `post-mail`, awake or asleep.
#[must_use]
pub fn post_mail(asleep: bool) -> Option<Container> {
    let phase = if asleep {
        ContainerPhase::Asleep
    } else {
        ContainerPhase::Running
    };
    let v = json!({
        "id": format!("{:0<64}", "706f73746d61696c"),
        "name": "post-mail", "image": "axllent/mailpit", "image_digest": digest(9),
        "phase": phase, "created_ms": NOW - 2 * 1440 * MIN, "started_ms": NOW - 41 * MIN,
        "request": {
            "labels": {"dev.doze.stack": "post", "dev.doze.block": "mail", "dev.doze.port": "8025"},
            "ports": [{"host_ip": "127.0.0.1", "host_port": "Any", "container_port": 8025, "protocol": "Tcp"}],
        },
        "sleep": {"rule": "after", "idle_secs": 120},
        "stack": "post", "hostname": "mail.post.doze",
    });
    let mut c = Container::from(read::<ContainerView>(v)?);
    c.owner = doze_containers_client::control::Owner::of(&c.request.labels);
    if asleep {
        c.slept_at_ms = Some(NOW - 12 * MIN);
        c.last_memory_bytes = Some(31 * MB);
    } else {
        c.memory_bytes = Some(31 * MB);
        c.idle_since_ms = Some(NOW - 48_000);
    }
    Some(c)
}

/// The day with post-mail among its containers: `post` (awake) and `post-asleep`.
pub(super) fn named(name: &str) -> Option<EngineState> {
    let asleep = match name {
        "post" => false,
        "post-asleep" => true,
        _ => return None,
    };
    let mut e = day();
    e.containers.push(post_mail(asleep)?);
    Some(e)
}
