#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use serde_json::json;

fn one(name: &str, phase: &str, held: u64, project: Option<&str>) -> ContainerView {
    let mut v = json!({
        "id": format!("{name:0<64}"), "name": name, "image": "nginx", "phase": phase,
        "image_digest": format!("sha256:{}", "ab".repeat(32)),
        "created_ms": 1, "request": {}, "sleep": {"rule": "default"},
        "memory_bytes": held, "last_memory_bytes": held,
    });
    if let Some(p) = project {
        v["owner"] = json!({"kind": "compose", "project": p, "service": name});
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn the_counts_lead_each_project_is_headed_and_only_what_is_held_is_drawn() {
    let items = [
        one("solo", "running", 8 << 20, None),
        one("db", "asleep", 4 << 20, Some("shop")),
        one("web", "running", 2 << 20, Some("shop")),
    ];
    let said = draw(&items, 2, false, Paint::new(false));
    let lines: Vec<&str> = said.lines().collect();
    assert!(lines[0].contains("doze containers"), "{said}");
    assert!(
        lines[0].contains("2 awake") && lines[0].contains("1 asleep"),
        "{said}"
    );
    assert!(lines[0].contains("4.0 MB given back"), "{said}");
    let at = |start: &str| lines.iter().position(|l| l.starts_with(start)).unwrap();
    assert!(at("  on their own ─") < at("  shop ─"), "{said}");
    assert!(!said.contains("PART OF"), "{said}");
    // The largest fills its bar, a quarter of it two cells, and a sleeper none.
    let bar = |name: &str| {
        let c = items.iter().find(|c| c.name == name).unwrap();
        super::bar(c, 8 << 20)
            .0
            .first()
            .map_or(0, |s| s.text.chars().count())
    };
    assert_eq!((bar("solo"), bar("web")), (8, 2));
    assert!(super::bar(&items[1], 8 << 20).plain().chars().count() == BAR);
}

#[test]
fn containers_run_by_hand_alone_have_no_heading() {
    let said = draw(
        &[one("solo", "running", 1, None)],
        2,
        false,
        Paint::new(false),
    );
    assert!(!said.contains("on their own"), "{said}");
}
