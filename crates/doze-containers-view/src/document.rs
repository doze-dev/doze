//! A container as one JSON document (`doze/v2`): what `inspect` prints and what the live view's Inspect shows, so
//! that the two are the same.
//!
//! The field rules are `-o json`'s: camelCase, units in the name (`Bytes`, `Ms`), times as RFC 3339 UTC strings,
//! absent rather than `null`, and `schema` and `kind` on the document.

use crate::container::{self, GroupKind};
use crate::{Container, Here, address};
use doze_containers_proto::control::{ContainerPhase, Sleep};
use serde_json::{Map, Value, json};

/// The version of the documents' fields.
pub const SCHEMA: &str = "doze/v2";

/// `c` as a `Container` document; `here`: how far a name gets on this machine. `address` is what the list shows
/// (docs/addresses.md), `url` the web address with its scheme, `addresses` every port at its name, `published` each
/// published port with a fixed host side (a port the engine picked is left out).
#[must_use]
pub fn container(c: &Container, here: Here) -> Value {
    let published: Vec<Value> = container::ports(c)
        .iter()
        .filter(|p| p.host.is_some())
        .map(|p| present(json!({"host": p.host, "container": p.container, "proto": p.proto})))
        .collect();
    let reached = address::of(c, here);
    let addresses: Vec<String> = reached
        .iter()
        .flat_map(|a| std::iter::once(a.shown.clone()).chain(a.more.iter().cloned()))
        .collect();
    present(json!({
        "schema": SCHEMA,
        "kind": "Container",
        "id": c.id,
        "name": c.name,
        "image": c.image,
        "imageDigest": c.image_digest.to_string(),
        "state": container::state(c),
        "dockerState": container::docker_state(c.phase),
        "exitCode": (c.phase == ContainerPhase::Exited).then_some(c.exit_code).flatten(),
        "health": c.health,
        // What it is part of, a Compose project or a stack. `project` held the stack alone; it stays for one release
        // for whatever reads it.
        "partOf": part_of(c),
        "project": c.owner.stack(),
        "hostname": c.hostname,
        "address": reached.as_ref().map(|a| a.shown.clone()),
        "url": reached.as_ref().filter(|a| a.web).map(|a| a.copy.clone()),
        "addresses": addresses,
        "published": published,
        "sleep": sleep(c.sleep),
        "createdAt": rfc3339(c.created_ms),
        "startedAt": c.started_ms.map(rfc3339),
        "sleptAt": c.slept_at_ms.map(rfc3339),
        "lastMemoryBytes": c.last_memory_bytes,
        "memoryBytes": c.memory_bytes,
        "lastWake": c.last_wake.as_ref().map(|w| json!({
            "at": rfc3339(w.at_ms),
            "cause": w.cause,
            "tookMs": w.took_ms,
        })),
        "wakes": c.wakes,
    }))
}

/// `c` as `inspect` prints it: its [`container()`] document with `request`, what was asked for when it was made, without
/// what was not set.
#[must_use]
pub fn inspected(c: &Container, here: Here) -> Value {
    let mut d = container(c, here);
    if let (Value::Object(m), Ok(request)) = (&mut d, serde_json::to_value(&c.request)) {
        m.insert("request".into(), pruned(request));
    }
    d
}

/// A document as printed: keys sorted, indented.
#[must_use]
pub fn text(mut v: Value) -> String {
    v.sort_all_objects();
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn sleep(rule: Sleep) -> Value {
    match rule {
        Sleep::Default => json!({"mode": "default"}),
        Sleep::Never => json!({"mode": "never"}),
        Sleep::After(s) => json!({"mode": "after", "afterMs": u64::from(s) * 1000}),
    }
}

/// `{"kind": "compose", "name": "shop"}`, `{"kind": "stack", …}`; nothing for a container on its own.
fn part_of(c: &Container) -> Option<Value> {
    match GroupKind::of(c) {
        GroupKind::OnTheirOwn => None,
        GroupKind::Compose(name) => Some(json!({"kind": "compose", "name": name})),
        GroupKind::Stack(name) => Some(json!({"kind": "stack", "name": name})),
    }
}

/// An object without the fields that are `null`.
fn present(fields: Value) -> Value {
    match fields {
        Value::Object(m) => Value::Object(
            m.into_iter()
                .filter(|(_, v)| !v.is_null())
                .collect::<Map<_, _>>(),
        ),
        other => other,
    }
}

/// `v` with what was not set left out: absent rather than `null`, `false`, 0 or empty.
fn pruned(v: Value) -> Value {
    match v {
        Value::Object(mut m) => {
            m.retain(|_, v| {
                *v = pruned(v.take());
                match v {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64() != Some(0.0),
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                }
            });
            Value::Object(m)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(pruned).collect()),
        other => other,
    }
}

/// Milliseconds since the epoch as RFC 3339 UTC, to the second (`2026-12-04T09:12:44Z`).
#[must_use]
pub fn rfc3339(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's `civil_from_days`, for dates from 1970 on).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container as made;

    /// `doze containers inspect -o json`'s fields and their order.
    #[test]
    fn a_container_is_the_document_the_command_prints() {
        let mut c = made("api", ContainerPhase::Exited);
        c.exit_code = Some(1);
        c.created_ms = 1_765_012_364_000;
        c.sleep = Sleep::After(300);
        c.request.env = vec!["A=1".into()];
        let v = inspected(&c, Here::Fronted);
        assert_eq!(v["kind"], "Container");
        assert_eq!(v["schema"], SCHEMA);
        assert_eq!(v["exitCode"], 1);
        assert_eq!(v["createdAt"], "2025-12-06T09:12:44Z");
        assert_eq!(v["sleep"], json!({"mode": "after", "afterMs": 300_000}));
        assert_eq!(v["request"]["env"], json!(["A=1"]));
        let absent = ["health", "partOf", "sleptAt", "lastWake", "exit_code"];
        assert!(absent.iter().all(|f| v.get(f).is_none()), "{v}");
        assert!(
            v["request"].get("tty").is_none(),
            "not set, so not said: {v}"
        );
        let text = text(v);
        assert!(text.starts_with("{\n  \"addresses\": []"), "{text}");
    }
}
