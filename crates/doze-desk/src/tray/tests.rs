//! The menu's limits, its order, and what it says with much, little and nothing to say.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::StackKey;
use crate::attention::{Attention, Fix, FixKind, Item};
use crate::conn::Conn;
use crate::favourites::Favourite;
use doze_control::InstanceView;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 2026-11-05 14:05 UTC.
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_793_887_500)
}

fn stack(name: &str, running: bool, insts: serde_json::Value) -> StackView {
    let mut st = StackView::new(StackKey::new(format!("k-{name}")));
    (st.name, st.running) = (name.into(), running);
    st.link.conn = Conn::Live;
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(insts).unwrap());
    st
}

fn stopped(name: &str) -> StackView {
    stack(name, false, json!([]))
}

/// A running stack with nothing awake, whose last wake was `minutes` ago.
fn asleep(name: &str, minutes: u64) -> StackView {
    let mut st = stack(
        name,
        true,
        json!([{"name": "api", "kind": "app", "state": "reaped"}]),
    );
    st.since = Some(now() - Duration::from_secs(minutes * 60));
    st
}

fn awake(name: &str) -> StackView {
    stack(
        name,
        true,
        json!([{"name": "api", "kind": "app", "state": "active", "open_url": format!("http://api.{name}.doze")}]),
    )
}

fn crashing(name: &str) -> StackView {
    stack(
        name,
        true,
        json!([{"name": "search", "kind": "service", "state": "crashing", "restart_count": 2, "restart_max": 5}]),
    )
}

fn shop() -> StackView {
    let mb = 1 << 20;
    stack(
        "shop",
        true,
        json!([
            {"name": "api", "kind": "app", "state": "active", "ram": 48 * mb},
            {"name": "web", "kind": "app", "state": "active", "ram": 212 * mb, "https": "https://shop.acme.dev"},
            {"name": "db", "kind": "module", "state": "idle", "ram": 90 * mb},
            {"name": "migrate", "kind": "task", "state": "done"},
            {"name": "cache", "kind": "module", "state": "reaped"},
        ]),
    )
}

fn red(id: &str) -> Item {
    Item {
        id: id.into(),
        red: true,
        title: format!("{id} keeps crashing"),
        stack: "shop".into(),
        fixes: vec![
            Fix::new("Logs", FixKind::Show),
            Fix::new("Restart", FixKind::Do).verb("restart"),
        ],
        ..Item::default()
    }
}

/// The bell with `red` crashes and `yellow` things worth doing.
fn bell(reds: usize, yellow: usize) -> Attention {
    Attention {
        red: reds,
        yellow,
        items: (0..reds).map(|i| red(&format!("s{i}"))).collect(),
        ..Attention::default()
    }
}

fn menu_of(stacks: &[StackView], favourites: &[Favourite]) -> Vec<Entry> {
    menu(
        &build(stacks, now()),
        &Bar {
            stacks,
            favourites,
            ..Bar::default()
        },
    )
}

/// The menu's own lines, without what is in its submenus.
fn top(entries: &[Entry]) -> Vec<String> {
    text(entries)
        .lines()
        .filter(|l| !l.starts_with(' '))
        .map(str::to_owned)
        .collect()
}

fn sub<'a>(entries: &'a [Entry], starts: &str) -> &'a [Entry] {
    entries
        .iter()
        .find_map(|e| match e {
            Entry::Submenu { title, entries } if title.starts_with(starts) => {
                Some(entries.as_slice())
            }
            _ => None,
        })
        .unwrap()
}

fn cmd(entries: &[Entry], starts: &str) -> Cmd {
    entries
        .iter()
        .find_map(|e| match e {
            Entry::Item { cmd, title, .. } if title.starts_with(starts) => Some(cmd.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn a_stacks_line_says_what_is_awake_or_what_is_wrong() {
    let m = build(&[shop(), crashing("data"), stopped("acme")], now());
    assert!(m.needs_you, "a crashing service turns the alert mark on");
    assert_eq!(m.tooltip, "doze · 2 awake");
    let lines: Vec<(&str, &str)> = m
        .lines
        .iter()
        .map(|l| (l.name.as_str(), l.sub.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("acme", "stopped"),
            ("data", "search is crashing · try 2 of 5"),
            ("shop", "2 awake · 1 dozing · 350 MB")
        ]
    );
    assert_eq!(build(&[], now()).tooltip, "doze");
    assert_eq!(build(&[stopped("")], now()).lines[0].name, "a stack");
}

#[test]
fn a_stack_whose_daemon_does_not_answer_says_so_and_one_just_dropped_is_connecting() {
    let said = |st: &StackView| build(std::slice::from_ref(st), now()).lines[0].sub.clone();
    let mut st = stack("shop", true, json!([]));
    st.link.conn = Conn::Down;
    st.link.down_since = Some(now() - crate::LOST_AFTER);
    assert_eq!(said(&st), "doze does not answer");
    st.link.down_since = Some(now());
    assert_eq!(said(&st), "connecting…");
    assert_eq!(said(&asleep("shop", 1)), crate::ALL_ASLEEP);
    assert_eq!(said(&awake("shop")), "1 awake");
}

#[test]
fn a_full_menu_has_three_problems_five_favourites_and_five_running_stacks() {
    let mut stacks: Vec<StackView> = (0..9).map(|i| awake(&format!("run{i}"))).collect();
    stacks.extend((0..4).map(|i| stopped(&format!("down{i}"))));
    let mut favourites: Vec<Favourite> = vec![Favourite::of(&stacks[8], "api")];
    favourites.extend(stacks.iter().take(3).map(|s| Favourite::of(s, "")));
    favourites.push(Favourite::of(&stacks[9], ""));
    // Two more than there can be, as a file edited by hand might hold.
    favourites.extend(stacks.iter().skip(10).take(2).map(|s| Favourite::of(s, "")));
    let e = menu(
        &build(&stacks, now()),
        &Bar {
            needs: Some(&bell(5, 2)),
            stacks: &stacks,
            favourites: &favourites,
            containers: (4, 3),
        },
    );
    assert_eq!(
        top(&e),
        [
            "[Needs you · 5]",
            "⚠︎  s0 keeps crashing   ·   shop  ▸",
            "⚠︎  s1 keeps crashing   ·   shop  ▸",
            "⚠︎  s2 keeps crashing   ·   shop  ▸",
            "2 more, 2 things worth doing   ·   opens doze",
            "────────",
            "[Favourites]",
            "●  run8 api   ·   opens the page",
            "●  run0   ·   1 awake  ▸",
            "●  run1   ·   1 awake  ▸",
            "●  run2   ·   1 awake  ▸",
            "○  down0   ·   stopped  ▸",
            "────────",
            "[Running]",
            "●  run3   ·   1 awake  ▸",
            "●  run4   ·   1 awake  ▸",
            "●  run5   ·   1 awake  ▸",
            "●  run6   ·   1 awake  ▸",
            "●  run7   ·   1 awake  ▸",
            "All stacks…   ·   1 more running, 1 stopped   ·   opens doze",
            "────────",
            "Containers · 3 running   ·   opens doze",
            "────────",
            "Open doze",
            "Search or do…    ⌘K",
            "Settings…    ⌘,",
            "Quit doze   ·   stacks keep running    ⌘Q",
        ]
    );
}

#[test]
fn nothing_is_nested_deeper_than_one_submenu() {
    let stacks = [shop(), crashing("data"), stopped("acme")];
    let a = bell(2, 0);
    let e = menu(
        &build(&stacks, now()),
        &Bar {
            needs: Some(&a),
            stacks: &stacks,
            favourites: &[Favourite::of(&stacks[2], "")],
            containers: (1, 0),
        },
    );
    let inner: Vec<&Entry> = e
        .iter()
        .filter_map(|e| match e {
            Entry::Submenu { entries, .. } => Some(entries),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!inner.is_empty());
    assert!(!inner.iter().any(|e| matches!(e, Entry::Submenu { .. })));
}

#[test]
fn which_five_of_many_running_are_listed_and_in_what_order() {
    // Listed: the crashing one, the awake one, then those woken most recently; always by name.
    let stacks = [
        asleep("a-old", 90),
        asleep("b", 10),
        crashing("z-crash"),
        asleep("c", 30),
        asleep("d", 20),
        awake("y-awake"),
        asleep("e-old", 80),
    ];
    let listed = |stacks: &[StackView]| -> Vec<String> {
        let m = build(stacks, now());
        let up: Vec<&Line> = m.lines.iter().collect();
        shown(&up).iter().map(|l| l.name.clone()).collect()
    };
    assert_eq!(listed(&stacks), ["b", "c", "d", "y-awake", "z-crash"]);
    // One of the listed wakes: the others stay where they are.
    let mut woke = stacks.clone();
    woke[1] = awake("b");
    assert_eq!(listed(&woke), listed(&stacks));
}

#[test]
fn a_wake_in_the_journal_counts_as_use() {
    let mut st = asleep("shop", 90);
    let at = now() - Duration::from_secs(60);
    let e = |kind: &str, at| doze_control::Event {
        kind: kind.into(),
        time: doze_control::time::Timestamp::from_system_time(at),
        ..doze_control::Event::default()
    };
    st.events = Arc::new(vec![e("wake", at), e("sleep", now())].into());
    assert_eq!(build(&[st], now()).lines[0].used, Some(at));
}

#[test]
fn a_running_stacks_submenu_is_the_whole_stacks_few_actions() {
    let stacks = [shop(), stopped("acme"), asleep("quiet", 5)];
    let e = menu_of(&stacks, &[Favourite::of(&stacks[1], "")]);
    assert_eq!(
        text(sub(&e, "●  shop")),
        "Open in doze\nOpen its page\n────────\nSleep everything\nDown\n"
    );
    assert_eq!(
        cmd(sub(&e, "●  shop"), "Open its page"),
        Cmd::OpenUrl("https://shop.acme.dev".into())
    );
    assert_eq!(
        text(sub(&e, "●  quiet")),
        "Open in doze\n────────\nDown\n",
        "nothing to sleep, no page"
    );
    let acme = sub(&e, "○  acme");
    assert_eq!(text(acme), "Open in doze\n────────\nUp\n");
    assert_eq!(
        cmd(acme, "Up"),
        Cmd::Stack(StackKey::new("k-acme"), StackCmd::Up)
    );
}

#[test]
fn a_starred_page_opens_or_leads_to_what_is_shut_and_a_gone_one_is_not_shown() {
    let stacks = [awake("market"), stopped("shop")];
    let gone = Favourite {
        key: "k-gone".into(),
        stack: "gone".into(),
        service: String::new(),
    };
    let favourites = [
        Favourite::of(&stacks[0], "api"),
        Favourite::of(&stacks[1], "web"),
        gone.clone(),
        Favourite::of(&stacks[0], "renamed"),
    ];
    let e = menu_of(&stacks, &favourites);
    assert_eq!(
        top(&e)[..7],
        [
            "[Favourites]",
            "●  market api   ·   opens the page",
            "○  shop web   ·   opens doze",
            "────────",
            // The stack of a starred page is not a favourite itself.
            "[Running]",
            "●  market   ·   1 awake  ▸",
            "All stacks…   ·   1 stopped   ·   opens doze",
        ]
    );
    assert_eq!(
        cmd(&e, "●  market api"),
        Cmd::OpenUrl("http://api.market.doze".into())
    );
    // Its stack is down: an address would start nothing.
    assert_eq!(
        cmd(&e, "○  shop web"),
        Cmd::OpenStack(StackKey::new("k-shop"))
    );
    assert_eq!(top(&menu_of(&stacks, &[gone]))[0], "[Running]");
    // One in trouble says so in words, not by its mark alone, and still opens.
    let bad = [stack(
        "market",
        true,
        json!([{"name": "web", "kind": "app", "state": "crashing", "open_url": "http://web.market.doze"}]),
    )];
    assert_eq!(
        top(&menu_of(&bad, &[Favourite::of(&bad[0], "web")]))[1],
        "⚠︎  market web   ·   crashing   ·   opens the page"
    );
}

#[test]
fn with_nothing_to_list_the_menu_is_short_and_still_leads_somewhere() {
    assert_eq!(
        top(&menu_of(&[], &[]))[..4],
        ["(No stacks yet)", "Open a folder…", "────────", "Open doze"]
    );
    let stacks = [stopped("shop"), stopped("acme")];
    assert_eq!(
        top(&menu_of(&stacks, &[]))[..4],
        [
            "(Nothing is running)",
            "All stacks…   ·   2 stopped   ·   opens doze",
            "────────",
            "Open doze"
        ]
    );
    // Everything running is starred: no empty heading, and no claim that nothing runs.
    let one = [awake("market")];
    assert_eq!(
        top(&menu_of(&one, &[Favourite::of(&one[0], "")]))[..4],
        [
            "[Favourites]",
            "●  market   ·   1 awake  ▸",
            "────────",
            "All stacks…   ·   opens doze"
        ]
    );
    let none_run = Bar {
        containers: (2, 0),
        ..Bar::default()
    };
    let e = menu(&build(&[], now()), &none_run);
    assert!(top(&e).contains(&"Containers · none running   ·   opens doze".to_owned()));
}

#[test]
fn needs_you_counts_all_and_lists_three() {
    let fixed = Item {
        fixed: true,
        ..red("f")
    };
    let only_fixed = Attention {
        items: vec![fixed],
        ..Attention::default()
    };
    let cases = [
        ("nothing", Attention::default(), "", 0, ""),
        ("fixed is not listed", only_fixed, "", 0, ""),
        ("yellow only", bell(0, 1), "", 0, "1 thing worth doing"),
        (
            "one of each",
            bell(1, 1),
            "Needs you · 1",
            1,
            "1 thing worth doing",
        ),
        ("four red", bell(4, 0), "Needs you · 4", 3, "1 more"),
    ];
    for (name, a, header, lines, rest) in cases {
        let n = needs_of(&a);
        assert_eq!(
            (n.header.as_str(), n.lines.len(), n.rest.as_str()),
            (header, lines, rest),
            "{name}"
        );
    }
    let n = needs_of(&bell(1, 0));
    assert_eq!(n.lines[0].fix.as_ref().unwrap().label, "Restart");
}

#[test]
fn a_countdown_in_a_detail_does_not_change_the_signature() {
    let of = |a: &Attention| {
        menu(
            &Model::default(),
            &Bar {
                needs: Some(a),
                ..Bar::default()
            },
        )
    };
    let mut a = bell(1, 0);
    a.items[0].detail = "boom · try 3 of 5, next in 4s".into();
    let first = of(&a);
    a.items[0].detail = "boom · try 3 of 5, next in 3s".into();
    let second = of(&a);
    assert_ne!(first, second);
    assert_eq!(signature(&first), signature(&second));
    a.items[0].title = "api did not become ready".into();
    assert_ne!(signature(&first), signature(&of(&a)));
}

/// What a stack that does not answer had awake is not counted, and the bar's hover says that it does not answer.
#[test]
fn a_stack_that_does_not_answer_is_not_said_to_be_awake() {
    let lost = |name: &str| {
        let mut st = awake(name);
        st.link.conn = Conn::Down;
        st.link.down_since = Some(now() - Duration::from_secs(60));
        st
    };
    let tip = |all: &[StackView]| build(all, now()).tooltip;
    assert_eq!(tip(&[awake("a"), awake("b")]), "doze · 2 awake");
    assert_eq!(
        tip(&[awake("a"), lost("b")]),
        "doze · 1 awake · 1 does not answer"
    );
    assert_eq!(tip(&[lost("b")]), "doze · does not answer");
    let m = build(&[lost("b")], now());
    assert_eq!(m.lines[0].sub, "doze does not answer");
    assert!(m.lines[0].trouble);
}
