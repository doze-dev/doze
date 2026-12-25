//! The band under a small map when some of what a stack uses is shared with other stacks: its own on the left, those
//! beside them, each side with its caption; and the one caption it always had when nothing is.

#![allow(clippy::unwrap_used)]

use doze_map::{CaptionKind, Instance, Kind, Layout, Options, Role, layout};

fn stack(db: Kind, own: &[&str]) -> Layout {
    let mut needs = own.to_vec();
    needs.push("db");
    let mut ins = vec![Instance::new("api", Kind::App, &needs)];
    ins.extend(own.iter().map(|n| Instance::new(n, Kind::Module, &[])));
    ins.push(Instance::new("db", db, &[]));
    layout(&ins, &Options::default())
}

fn band(l: &Layout) -> Vec<(&str, &str)> {
    l.captions
        .iter()
        .filter(|c| c.kind == CaptionKind::Band)
        .map(|c| (c.text.as_str(), c.sub.as_str()))
        .collect()
}

const SHARED: (&str, &str) = ("Shared", "other stacks use these too");

#[test]
fn its_own_are_on_the_left_and_the_shared_beside_them() {
    let l = stack(Kind::SharedContainer, &["queue"]);
    assert_eq!(band(&l), [("This stack’s own", ""), SHARED]);
    let at = |name: &str| l.cards.iter().find(|c| c.name == name).unwrap().rect;
    assert!(at("queue").right() < at("db").x);
    assert!((at("queue").y - at("db").y).abs() < 0.5);
}

#[test]
fn where_a_row_does_not_hold_both_the_shared_go_under() {
    let l = stack(Kind::SharedContainer, &["a", "b", "c", "d", "e", "f", "g"]);
    let low = |name: &str| l.cards.iter().find(|c| c.name == name).unwrap().rect;
    assert!(low("db").y > low("g").bottom());
    let cards: Vec<_> = l.cards.iter().filter(|c| c.role == Role::Shared).collect();
    for (i, a) in cards.iter().enumerate() {
        assert!(
            cards
                .iter()
                .skip(i + 1)
                .all(|b| !a.rect.intersects(&b.rect))
        );
    }
}

#[test]
fn a_stack_with_only_shared_ones_has_the_one_caption() {
    assert_eq!(band(&stack(Kind::SharedContainer, &[])), [SHARED]);
}

#[test]
fn a_stack_that_shares_nothing_keeps_its_band_as_it_was() {
    let l = stack(Kind::Module, &["queue"]);
    assert_eq!(band(&l).len(), 1);
    assert_ne!(band(&l).first(), Some(&SHARED));
}
