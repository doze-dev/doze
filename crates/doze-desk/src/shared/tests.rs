#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::act::Dialog;
use crate::conn::Conn;
use crate::containers::EngineState;
use crate::containers::order::{Sort, SortBy, Status};
use doze_control::fixture::Script;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The fixture's moment.
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

/// A stack as the hub has it, from a script of the shared-containers fixture.
fn stack(script: &str) -> StackView {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../doze-control/testdata/shared/{script}.ndjson"));
    let r = Script::load(&path).unwrap().status;
    let mut st = StackView::new(StackKey::new(format!("/k/{}", r.stack)));
    st.name = r.stack;
    st.dir = r.dir;
    st.running = true;
    st.link.conn = Conn::Live;
    st.idle_timeout = r.idle_timeout.to_std();
    st.instances = Arc::new(r.instances);
    st
}

struct World {
    owner: Option<StackView>,
    stacks: Vec<StackView>,
}

impl World {
    fn new() -> World {
        World {
            owner: Some(stack("shared")),
            stacks: vec![stack("market"), stack("shop")],
        }
    }

    fn all(&self) -> Vec<Shared> {
        all(Seen {
            owner: self.owner.as_ref(),
            stacks: &self.stacks,
            folder: &|d| d != "~/Code/blog",
        })
    }

    fn postgres(&self) -> Shared {
        find(&self.all(), "postgres:18").unwrap().clone()
    }
}

/// The question as it is read: its title, its rows, its buttons.
fn read(d: &Dialog) -> Vec<String> {
    let mut out = vec![d.title.clone()];
    out.extend(d.facts.iter().map(|f| {
        let text: String = f
            .spans
            .iter()
            .map(|s| {
                if s.strong {
                    format!("*{}*", s.text)
                } else {
                    s.text.clone()
                }
            })
            .collect();
        format!("{}: {text}", f.k)
    }));
    if !d.type_name.is_empty() {
        out.push(format!("type {}", d.type_name));
    }
    out.extend(d.foot.iter().cloned());
    out.push(
        d.buttons
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out
}

#[test]
fn a_shared_container_is_called_by_its_image() {
    for (image, k, name, word) in [
        ("postgres:18", "postgres:18", "postgres:18", "postgres"),
        ("valkey/valkey:9", "valkey/valkey:9", "valkey:9", "valkey"),
        (
            "docker.io/library/postgres:18",
            "docker.io/library/postgres:18",
            "postgres:18",
            "postgres",
        ),
        ("nginx", "nginx:latest", "nginx", "nginx"),
    ] {
        assert_eq!(
            (key(image).as_str(), short(image), called(image)),
            (k, name, word)
        );
        assert!(is_key(&key(image)), "{image} is never a container's name");
    }
}

#[test]
fn the_group_has_a_row_for_each_with_who_uses_it() {
    let w = World::new();
    let g = group(
        &w.all(),
        &EngineState::default(),
        (None, Sort::default()),
        now(),
    )
    .unwrap();
    assert_eq!(
        (g.title.as_str(), g.sub.as_str()),
        (
            "Shared",
            "one copy of each, used by every stack that asks for it"
        )
    );
    let rows: Vec<String> = g
        .rows
        .iter()
        .map(|r| {
            format!(
                "{} | {} · {} | {} | {} | {} | {}",
                r.name, r.look.word, r.because, r.engine, r.address, r.mem, r.on
            )
        })
        .collect();
    // blog's folder is gone: it uses nothing, so only the page lists it.
    assert_eq!(
        rows,
        [
            "postgres:18 | awake · market, shop | postgres:18 | postgres-18.shared.doze:5432 | 64 MB | true",
            "valkey:9 | asleep · market, shop | valkey/valkey:9 | valkey-9.shared.doze:6379 |  | true",
        ]
    );
    let asleep = group(
        &w.all(),
        &EngineState::default(),
        (Some(Status::Asleep), Sort::default()),
        now(),
    )
    .unwrap();
    assert_eq!(asleep.rows.len(), 1);
    assert!(
        group(
            &w.all(),
            &EngineState::default(),
            (Some(Status::Failed), Sort::default()),
            now()
        )
        .is_none()
    );
    let turned = Sort {
        by: SortBy::Name,
        reversed: true,
    };
    assert_eq!(
        group(&w.all(), &EngineState::default(), (None, turned), now())
            .unwrap()
            .rows[0]
            .name,
        "valkey:9"
    );
}

#[test]
fn while_dozes_own_daemon_is_away_each_reads_restarting_and_its_users_are_known() {
    let mut w = World::new();
    w.owner = None;
    let all = w.all();
    let g = group(
        &all,
        &EngineState::default(),
        (None, Sort::default()),
        now(),
    )
    .unwrap();
    let rows: Vec<String> = g
        .rows
        .iter()
        .map(|r| format!("{} {} · {}", r.name, r.look.word, r.because))
        .collect();
    assert_eq!(
        rows,
        [
            "postgres:18 restarting · market, shop",
            "valkey:9 restarting · market, shop"
        ]
    );
    let p = page(&w.postgres(), now(), None);
    assert!(
        p.verbs.is_empty() && p.menu.is_empty(),
        "nobody is there to ask"
    );
}

#[test]
fn the_page_says_who_uses_it_why_it_is_awake_and_how_to_connect() {
    let w = World::new();
    let p = page(&w.postgres(), now(), None);
    assert_eq!(p.lead, "shared · awake for 3m · 2 stacks use it");
    assert_eq!(p.verbs, [SharedAct::Restart, SharedAct::Sleep]);
    assert_eq!(p.menu, [SharedAct::Off, SharedAct::Reset]);
    assert_eq!(
        p.used_sub,
        "each stack has a database, a user and a password of its own here"
    );
    let used: Vec<String> = p
        .used
        .iter()
        .map(|u| {
            let act = match &u.act {
                Some(Act::Open(_)) => "open",
                Some(Act::Delete { .. }) => "delete",
                None => "",
            };
            format!("{} {} {} [{}] {act}", u.stack, u.folder, u.said, u.running)
        })
        .collect();
    assert_eq!(
        used,
        [
            "market ~/Code/market ready [true] open",
            "shop ~/Code/shop ready [true] open",
            "blog ~/Code/blog folder is gone, data kept [false] delete",
        ]
    );
    assert_eq!(p.why.title, "Why it’s awake");
    assert_eq!(p.why.pill, "12 open connections");
    assert_eq!(p.why.beside, "from any stack; nothing else holds it");
    assert_eq!(
        p.why.then,
        "When the last one closes it sleeps after 2m. The next connection wakes it."
    );
    assert_eq!(p.connect.address, "postgres-18.shared.doze:5432");
    // Nobody signs in as the server's owner: each stack's own URL is the way in, and this is the way to it.
    assert_eq!(p.connect.url, "each stack’s own, on its page");
    let ways: Vec<_> = p
        .connect
        .ways
        .iter()
        .map(|w| (&*w.stack, &*w.name))
        .collect();
    assert_eq!(ways, [("market", "postgres"), ("shop", "db")]);
    assert_eq!(
        (p.memory.0.as_str(), p.memory.1),
        ("64 MB", "for all stacks")
    );
    assert_eq!(
        (p.conns.0.as_str(), p.conns.1),
        ("12", "all stacks together")
    );
}

#[test]
fn a_part_says_how_far_it_is() {
    let w = World {
        owner: Some(stack("shared-states")),
        stacks: vec![stack("shop-states")],
    };
    let says = |image: &str| {
        let all = w.all();
        let p = page(find(&all, image).unwrap(), now(), None);
        let mine = p.used.into_iter().find(|u| u.stack == "shop").unwrap();
        format!("{} ({})", mine.said, mine.tone)
    };
    assert_eq!(says("postgres:18"), "ready (good)");
    assert_eq!(says("postgres:14"), "not made yet (dim)");
    assert_eq!(says("postgres:12"), "being reset (cool)");
    assert!(
        says("postgres:13").starts_with("the shared postgres-13 could not be made ready for shop")
    );
    // Its own state is not one stack's: a stack's setup that failed does not make the container fail.
    let one = find(&w.all(), "postgres:13").unwrap().words();
    assert_eq!(words::look(&one).word(), "asleep");
}

#[test]
fn a_stacks_reset_deletes_its_own_part_alone() {
    let w = World::new();
    let pg = w.postgres();
    let d = reset_part_dialog(&w.stacks[0], "postgres", Some(&pg));
    assert_eq!(
        read(&d),
        [
            "reset postgres · this deletes market’s data",
            "deletes: *market*’s database in the shared postgres",
            "keeps: *shop*’s and *blog*’s data, and market’s password",
            "stops: identity, catalog, orders, payments, recommendations",
            "then: they start again on an empty database, and their migrations run",
            "way back: *none.* There is no snapshot.",
            "type postgres",
            "From a script: doze reset postgres --yes",
            "Reset postgres | Cancel",
        ]
    );
    assert!(d.danger && d.default == 1, "Cancel is the default");
    // Its own daemon does it: the verb is the stack's, on its own name for it.
    assert_eq!(d.buttons[0].verb, "reset");
    assert_eq!(d.buttons[0].targets, ["postgres"]);
}

#[test]
fn a_whole_reset_deletes_everybodys() {
    let w = World::new();
    assert_eq!(
        read(&reset_all_dialog(&w.postgres())),
        [
            "reset postgres:18 · this deletes the data of 3 stacks",
            "deletes: the data of *market*, *shop* and *blog* (its folder is gone)",
            "keeps: nothing; each stack’s part is made again, empty",
            "stops: postgres, for every stack connected to it",
            "then: what runs in market and shop fails until you restart it",
            "way back: *none.* There is no snapshot.",
            "type postgres:18",
            "From a script: doze containers reset postgres:18 --yes",
            "Reset postgres:18 | Cancel",
        ]
    );
}

#[test]
fn a_sleep_asks_only_while_it_is_in_use() {
    let w = World::new();
    let d = sleep_dialog(&w.postgres(), SharedAct::Sleep);
    assert!(d.needed && !d.danger);
    assert_eq!(
        read(&d),
        [
            "sleep postgres:18 · it is in use",
            "closes: 12 open connections",
            "used by: *market* and *shop*, both running",
            "then: it wakes again when one of them connects",
            "keeps: all data",
            "Sleep it | Cancel",
        ]
    );
    let all = w.all();
    let valkey = find(&all, "valkey/valkey:9").unwrap();
    assert!(
        !sleep_dialog(valkey, SharedAct::Sleep).needed,
        "nobody is connected"
    );
}

#[test]
fn turning_shared_on_or_off_starts_empty_and_says_so() {
    let w = World::new();
    let shop = &w.stacks[1];
    let t = |shared| Turned {
        name: "db".into(),
        image: "postgres:18".into(),
        shared,
    };
    // The fixture's shop has no task: its migrations are said only when it has one.
    assert_eq!(
        read(&turned_dialog(shop, &[t(true)])),
        [
            "db is now shared · it starts empty",
            "starts with: an empty database in the shared postgres:18",
            "keeps: shop’s old data, listed in Containers",
            "Start empty | Cancel",
        ]
    );
    let mut with = shop.clone();
    let mut migrate = with.instances[0].clone();
    (migrate.name, migrate.kind) = ("migrate".into(), "task".into());
    migrate.needs = vec!["db".into()];
    std::sync::Arc::make_mut(&mut with.instances).push(migrate);
    assert!(
        read(&turned_dialog(&with, &[t(true)]))
            .contains(&"then: shop’s migrations run on the new one".to_owned())
    );
    let own = turned_dialog(shop, &[t(false)]);
    assert_eq!(own.title, "db is now its own container · it starts empty");
    assert!(!turned_dialog(shop, &[]).needed);
}

#[test]
fn a_folder_that_is_gone_can_be_let_go() {
    let w = World::new();
    let pg = w.postgres();
    let blog = pg.users.iter().find(|u| u.gone).unwrap();
    let d = forget_dialog(&pg, blog);
    assert_eq!(read(&d)[0], "delete blog’s data · its folder is gone");
    assert_eq!(d.buttons[0].targets, ["~/Code/blog"]);
}

#[test]
fn a_stack_leaves_what_is_shared_alone_and_says_so() {
    let w = World::new();
    use doze_control::Verb;
    assert_eq!(
        refused("postgres", Verb::Sleep).unwrap(),
        "postgres is shared with other stacks: sleep it in Containers"
    );
    assert_eq!(
        refused("postgres", Verb::Reset),
        None,
        "its own part may be reset"
    );
    // The unfolded view knows no state, so nothing of it is said to be awake.
    assert_eq!(left_alone(&w.stacks[0]), None);
}
