//! Containers several stacks share, through the hub and fixture daemons on real sockets: doze's own daemon for them is
//! in no list, and each stack is told of its shared containers what that daemon says.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Home, daemon, shared_script, until, wait};
use doze_containers_view::shared::Agreed;
use doze_control::Frame;
use doze_control::fixture::FixtureDaemon;
use doze_desk::{Batch, Hub, Parts, StackKey, StackView};
use doze_display::{self as words, Look};
use std::time::Duration;

struct World {
    // Held for as long as the hub reads them.
    #[cfg_attr(
        not(unix),
        expect(dead_code, reason = "only the daemon that freezes is put in its place")
    )]
    home: Home,
    _stacks: Vec<FixtureDaemon>,
    owner: FixtureDaemon,
    hub: Hub,
    market: StackKey,
    shop: StackKey,
    sharing: StackKey,
}

/// market and shop, and the daemon that runs what they share, each playing its script.
fn world(shop: &str, owner: &str) -> Option<World> {
    world_that_asks(shop, owner, None)
}

/// The same with a hub that asks who says nothing for `after`, on the real clock.
fn world_that_asks(shop: &str, owner: &str, after: Option<Duration>) -> Option<World> {
    let home = Home::new();
    let m = daemon("sh-market", shared_script("market"))?;
    let s = daemon("sh-shop", shared_script(shop))?;
    let owner = daemon("sh-owner", shared_script(owner))?;
    let (market, shop) = (home.stack("market-1", &m), home.stack("shop-1", &s));
    let sharing = home.sharing(&owner);
    let mut o = home.options();
    if let Some(after) = after {
        o.ask_after = after;
        o.clock = doze_desk::Clock::system();
    }
    let hub = Hub::start(o);
    let told = |s: &StackView| s.link.is_live() && !s.name.is_empty() && !s.instances.is_empty();
    until(&hub, &market, "market is live", told);
    until(&hub, &shop, "shop is live", told);
    wait("the owner is live", || {
        hub.sharing().is_some_and(|s| told(&s))
    });
    Some(World {
        home,
        _stacks: vec![m, s],
        owner,
        hub,
        market,
        shop,
        sharing,
    })
}

fn says(st: &StackView, name: &str) -> String {
    let snap = st.words();
    let v = snap.find(name).unwrap();
    format!(
        "{} · {}",
        words::look(v).word(),
        words::because(v, &snap, common::epoch())
    )
}

#[test]
fn the_daemon_that_runs_them_is_in_no_list_and_each_stack_says_what_it_says() {
    let Some(w) = world("shop", "shared") else {
        return;
    };
    let names: Vec<String> = w.hub.stacks().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["market", "shop"], "no stack is called shared");
    for (key, name) in [(&w.market, "postgres"), (&w.shop, "db")] {
        let st = w.hub.stack(key).unwrap();
        assert_eq!(says(&st, name), "awake · 12 connections, all stacks");
        let v = st.instance(name).unwrap();
        assert_eq!(v.ram, 0, "its memory is no stack's");
    }
    let shop = w.hub.stack(&w.shop).unwrap();
    assert_eq!(
        says(&shop, "reports-db"),
        "awake · 3 connections, all stacks"
    );
    assert_eq!(says(&shop, "cache"), "asleep · wakes on a connection");
    let pane = doze_desk::overview::pane(&shop, "db", common::epoch()).unwrap();
    assert_eq!(
        pane.sleeps,
        "after 2m with no stack connected. Its data stays; the next connection wakes it.",
        "by its own time, not shop's"
    );
    assert_eq!(pane.holders[0].text, "12 connections, all stacks");
}

#[test]
fn every_state_one_can_be_in_is_said() {
    let Some(w) = world("shop-states", "shared-states") else {
        return;
    };
    let st = w.hub.stack(&w.shop).unwrap();
    for (name, want) in [
        ("awake", "awake · 12 connections, all stacks"),
        ("dozing", "dozing · sleeps in 1:20"),
        ("asleep", "asleep · wakes on a connection"),
        ("waking", "waking · 5432 does not listen yet"),
        ("waiting", "waiting · for market to stop its apps"),
        ("crashing", "crashing · exit status 1"),
        ("off", "off · turned off in Containers"),
        ("restarting", "restarting · doze is bringing it back"),
        (
            "failed",
            "failed · data directory was initialized by another version",
        ),
        (
            "unavailable",
            "failed · its port 5432 on 127.0.0.1 is held by postgres (pid 812)",
        ),
        ("unknown", "unknown · the containers engine does not say"),
        (
            "refused",
            "refused · market uses the shared container \"postgres-18\" with other settings: POSTGRES_PASSWORD and command differ; write the settings as market has them, or give this one a name of its own, as in shared_name = \"shop-postgres-18\"",
        ),
    ] {
        assert_eq!(says(&st, name), want);
    }
}

#[test]
fn a_change_there_is_a_change_of_each_stack_that_shares_and_its_end_reads_restarting() {
    let Some(w) = world("shop", "shared") else {
        return;
    };
    let mut change = Batch::default();
    change.stacks.insert(w.sharing.clone(), Parts::INSTANCES);
    let all = w.hub.spread(&change);
    for k in [&w.market, &w.shop] {
        assert!(all.parts(k).contains(Parts::INSTANCES), "{k:?} hears of it");
    }
    // Its meters move the connections each of them shows, and nothing else.
    let mut meters = Batch::default();
    meters.stacks.insert(w.sharing.clone(), Parts::STATS);
    assert_eq!(w.hub.spread(&meters).parts(&w.market), Parts::STATS);
    let mut lines = Batch::default();
    lines.stacks.insert(w.sharing.clone(), Parts::LOGS);
    assert!(w.hub.spread(&lines).parts(&w.market).is_empty());

    // It sleeps there: both stacks say so.
    let mut slept = w.owner.status().instances;
    slept.retain(|v| v.name == "postgres-18");
    for v in &mut slept {
        v.state = "reaped".into();
        v.conns = 0;
        v.holders.clear();
    }
    w.owner.push(&Frame {
        topic: "instances".into(),
        instances: slept,
        ..Frame::default()
    });
    for (key, name) in [(&w.market, "postgres"), (&w.shop, "db")] {
        until(&w.hub, key, "it reads asleep", |s| {
            says(s, name) == "asleep · wakes on a connection"
        });
    }

    // Its daemon goes: nobody knows its state, and doze brings it back.
    w.owner.stop();
    until(&w.hub, &w.shop, "it reads restarting", |s| {
        s.words()
            .find("db")
            .is_some_and(|v| words::look(v) == Look::Restarting)
    });
}

/// Their daemon freezes while the app is connected to it: nothing brings that back, so it is not said to be restarting. The
/// connection it has stays open, and a new one is never answered.
#[cfg(unix)]
#[test]
fn a_daemon_that_freezes_is_said_to_and_not_that_they_restart() {
    let Some(w) = world_that_asks("shop", "shared", Some(Duration::from_millis(200))) else {
        return;
    };
    let mute = doze_control::fixture::temp_socket("sh-mute");
    let _mute = std::os::unix::net::UnixListener::bind(&mute).unwrap();
    w.home.route(&w.sharing, &mute);
    // It has five seconds to answer in.
    std::thread::sleep(Duration::from_secs(3));
    for (key, name) in [(&w.market, "postgres"), (&w.shop, "db")] {
        let st = until(&w.hub, key, "it is said to hang", |s| {
            s.words()
                .find(name)
                .is_some_and(|v| words::look(v) == Look::Unknown)
        });
        let said = says(&st, name);
        assert!(
            said.contains("daemon for shared containers") && said.contains("does not answer"),
            "{said}"
        );
    }
    // Its next word, on the connection it had.
    w.owner.push(&Frame {
        topic: "instances".into(),
        instances: w.owner.status().instances,
        ..Frame::default()
    });
    for (key, name) in [(&w.market, "postgres"), (&w.shop, "db")] {
        until(&w.hub, key, "it says what they do", |s| {
            says(s, name) == "awake · 12 connections, all stacks"
        });
    }
    let _ = std::fs::remove_file(mute);
}

/// The daemon that runs them is found as soon as a stack that shares one says something, not at the next look.
#[test]
fn a_stacks_word_has_its_shared_containers_daemon_looked_for() {
    let home = Home::new();
    let Some(s) = daemon("sh-early", shared_script("shop")) else {
        return;
    };
    let owner = daemon("sh-late", shared_script("shared")).unwrap();
    let shop = home.stack("shop-1", &s);
    let mut o = home.options();
    o.every = std::time::Duration::from_secs(600);
    let hub = Hub::start(o);
    until(&hub, &shop, "shop is live", |s| {
        s.link.is_live() && !s.instances.is_empty()
    });
    assert!(hub.sharing().is_none(), "nobody runs them yet");
    home.sharing(&owner);
    s.push(&Frame {
        topic: "instances".into(),
        instances: s.status().instances,
        ..Frame::default()
    });
    wait("the owner is found", || {
        hub.sharing().is_some_and(|o| o.link.is_live())
    });
}

/// On its way out its daemon turns it off: that is no word for one the person deletes. When the delete fails, what its
/// daemon says stands.
#[test]
fn one_that_is_deleted_keeps_its_last_word_until_it_is_gone() {
    use doze_desk::shared::{SharedAct, find};
    for fails in [false, true] {
        let mut script = shared_script("shared");
        let delay = std::time::Duration::from_millis(400);
        script.verb_delay = delay;
        if fails {
            script.fail.push(doze_control::fixture::Fail {
                key: "remove".into(),
                error: "it is in use".into(),
                code: String::new(),
            });
        }
        let home = Home::new();
        let Some(d) = daemon("sh-leaves", script) else {
            return;
        };
        let _key = home.sharing(&d);
        let hub = Hub::start(home.options());
        let look = |hub: &Hub| find(&hub.shared(), "mysql-8").map(|s| words::look(&s.words()));
        wait("the owner is live", || look(&hub) == Some(Look::Asleep));
        let other = hub.clone();
        // Its daemon answers no sooner than this; the word may change then, a moment before the delete has returned.
        let answers = std::time::Instant::now() + delay;
        let deleting = std::thread::spawn(move || {
            other.shared_act("shared:mysql-8", SharedAct::Delete, &Agreed::default())
        });
        wait("it is asked", || {
            d.requests().iter().any(|r| r.op == "remove")
        });
        let mut off = d.status().instances;
        off.retain(|v| v.name == "mysql-8");
        for v in &mut off {
            v.disabled = true;
        }
        d.push(&Frame {
            topic: "instances".into(),
            instances: off,
            ..Frame::default()
        });
        loop {
            let word = look(&hub);
            if std::time::Instant::now() >= answers {
                break;
            }
            assert_eq!(word, Some(Look::Asleep));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(deleting.join().unwrap().is_err(), fails);
        if fails {
            wait("what its daemon says", || look(&hub) == Some(Look::Off));
        } else {
            wait("it is gone", || look(&hub).is_none());
        }
    }
}

/// What the daemon was asked, as `op target`, reads aside.
fn asked(d: &FixtureDaemon) -> Vec<String> {
    d.requests()
        .into_iter()
        .filter(|r| !["", "status", "subscribe", "cancel"].contains(&r.op.as_str()))
        .map(|r| {
            let wiped = if r.wipe { ", wiped" } else { "" };
            let agreed = r
                .agreed
                .map_or_else(String::new, |a| format!(", only {}", a.join(" and ")));
            format!("{} {}{wiped}{agreed}", r.op, r.db)
        })
        .collect()
}

#[test]
fn each_act_asks_dozes_own_daemon_one_thing_by_its_block() {
    use doze_desk::shared::SharedAct;
    let Some(w) = world("shop", "shared") else {
        return;
    };
    for act in [
        SharedAct::Sleep,
        SharedAct::Wake,
        SharedAct::Restart,
        SharedAct::Off,
        SharedAct::On,
    ] {
        w.hub
            .shared_act("shared:valkey-9", act, &Agreed::default())
            .unwrap();
    }
    for (key, act) in [
        ("shared:valkey-9", SharedAct::Reset),
        ("shared:mysql-8", SharedAct::Delete),
    ] {
        let agreed = Agreed {
            loses: w.hub.shared_reset_plan(key).unwrap().agreed(),
            lets_go: Vec::new(),
        };
        w.hub.shared_act(key, act, &agreed).unwrap();
    }
    assert_eq!(
        asked(&w.owner),
        [
            "sleep valkey-9",
            "wake valkey-9",
            "restart valkey-9",
            "off valkey-9",
            "on valkey-9",
            "resetplan valkey-9",
            "reset valkey-9, only shared.valkey-9 and shared.valkey-9.data",
            "resetplan mysql-8",
            "remove mysql-8, wiped, only shared.mysql-8 and shared.mysql-8.data",
        ]
    );
    wait("it is not listed any more", || {
        doze_desk::shared::find(&w.hub.shared(), "mysql-8").is_none()
    });
    let e = w
        .hub
        .shared_act("mysql-9", SharedAct::Sleep, &Agreed::default())
        .unwrap_err();
    assert!(e.to_string().contains("nothing was sent"), "{e}");
}

/// What a reset did is said as a stack's own container's is; one that left data did not empty it.
#[test]
fn a_reset_says_what_it_did() {
    use doze_desk::shared::SharedAct;
    let answer = r#"{"answer":{"op":"reset","instance":"analytics","response":{"ok":true,"reset":{"deletes":[{"what":"container","name":"shared.analytics"}],"leaves":[{"what":"folder","name":"/work/seed","why":"a folder of this machine"}],"empty":false}}}}"#;
    let mut s = shared_script("shared");
    s.answers = doze_control::fixture::Script::parse("reset", answer)
        .unwrap()
        .answers;
    let home = Home::new();
    let Some(d) = daemon("sh-did", s) else {
        return;
    };
    let _owner = home.sharing(&d);
    let hub = Hub::start(home.options());
    wait("the owner is live", || {
        hub.sharing()
            .is_some_and(|s| s.link.is_live() && !s.instances.is_empty())
    });
    let did = hub
        .shared_act("shared:analytics", SharedAct::Reset, &Agreed::default())
        .unwrap();
    assert_eq!(
        did.as_deref(),
        Some(
            "analytics not emptied — deleted container shared.analytics; left folder /work/seed (a folder of this machine); the next wake starts it on what is left; its old data may be there"
        )
    );
}

#[test]
fn what_a_restart_touches_of_the_shared_ones_is_read_from_the_plan() {
    let home = Home::new();
    let mut s = shared_script("shop");
    let change = |change: &str| doze_control::ChangeView {
        instance: "db".into(),
        change: change.into(),
        kind: "container".into(),
        name: "postgres-18".into(),
    };
    s.plan = vec![change("update"), change("share")];
    s.differs = vec![doze_control::DiffersView {
        instance: "db".into(),
        name: "postgres-18".into(),
        why: doze_control::ShareDiffers {
            projects: vec![doze_control::ShareProject {
                name: "market".into(),
                dir: "/code/market".into(),
            }],
            settings: vec!["memory".into()],
            unseen: Vec::new(),
        },
    }];
    let Some(d) = daemon("sh-turn", s) else {
        return;
    };
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    until(&hub, &key, "shop is live", |s| s.link.is_live());
    let ahead = hub.ahead(&key);
    assert_eq!(ahead.differs.first().unwrap().why.projects, ["market"]);
    let turned = ahead.turned;
    assert_eq!(turned.len(), 1, "an ordinary change leaves no data behind");
    let one = turned.first().unwrap();
    assert_eq!((one.name.as_str(), one.shared), ("db", true));
}
