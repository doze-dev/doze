#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::act::{Dialog, StackAction};
use crate::conn::Conn;
use crate::containers::EngineState;
use crate::containers::order::{Sort, SortBy, Status};
use doze_control::fixture::Script;
use doze_control::{DiffersView, ShareDiffers, ShareProject, UnseenVolume};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The fixture's moment.
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

/// wiki's folder is gone.
pub(crate) fn folder(dir: &str) -> Folder {
    if dir == "~/Code/wiki" {
        Folder::Gone
    } else {
        Folder::Project
    }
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
            engine: &[],
            folder: &folder,
        })
    }

    fn postgres(&self) -> Shared {
        find(&self.all(), "postgres-18").unwrap().clone()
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

fn listed(w: &World, by: (Option<Status>, Sort)) -> Option<Vec<String>> {
    let g = group(&w.all(), &EngineState::default(), by, now())?;
    let line = |r: &crate::overview::Row| {
        format!(
            "{} | {} | {} · {} | {}",
            r.name, r.engine, r.look.word, r.because, r.address
        )
    };
    Some(g.rows.iter().map(line).collect())
}

#[test]
fn a_key_is_never_a_containers_name() {
    assert_eq!(key("postgres-18"), "shared:postgres-18");
    assert_eq!(name_of("shared:postgres-18"), Some("postgres-18"));
    assert!(!is_key("postgres-18"), "one made by hand has the bare name");
    let w = World::new();
    assert_eq!(
        find(&w.all(), "shared:analytics").unwrap().name,
        "analytics"
    );
}

/// Two of one image are two rows, told apart by name; one that is no database reads as they do.
#[test]
fn the_group_has_a_row_for_each_with_who_uses_it() {
    let w = World::new();
    assert_eq!(
        listed(&w, (None, Sort::default())).unwrap(),
        [
            "analytics | postgres:18 | awake · shop, blog | analytics.shared.doze:5433",
            "mysql-8 | mysql:8 | asleep · no stack uses it | mysql-8.shared.doze:3306",
            "postgres-18 | postgres:18 | awake · market, shop | postgres-18.shared.doze:5432",
            "rabbitmq-4 | rabbitmq:4 | awake · shop, blog | rabbitmq-4.shared.doze:5672",
            "valkey-9 | valkey/valkey:9 | asleep · market, shop | valkey-9.shared.doze:6379",
        ]
    );
    let n = |s| listed(&w, (Some(s), Sort::default())).map(|l| l.len());
    assert_eq!((n(Status::Asleep), n(Status::Failed)), (Some(2), None));
    let turned = Sort {
        by: SortBy::Name,
        reversed: true,
    };
    assert!(listed(&w, (None, turned)).unwrap()[0].starts_with("valkey-9"));
}

#[test]
fn while_dozes_own_daemon_is_away_each_reads_restarting_and_its_users_are_known() {
    let mut w = World::new();
    w.owner = None;
    let rows = listed(&w, (None, Sort::default())).unwrap();
    assert_eq!(
        rows.len(),
        4,
        "nobody asks for the one no stack uses: {rows:?}"
    );
    assert!(rows[0].contains("analytics | postgres:18 | restarting · shop"));
    assert!(rows[1].contains("postgres-18 | postgres:18 | restarting · market, shop"));
    let p = page(&w.postgres(), now(), None);
    assert!(
        p.verbs.is_empty() && p.menu.is_empty(),
        "nobody is there to ask"
    );
}

/// Its page has the address that every stack has, not that of the stack which was asked.
#[test]
fn one_known_only_from_a_stack_has_the_common_address() {
    let mut w = World::new();
    w.owner = None;
    let p = w.postgres();
    assert!(!p.known);
    assert_eq!(p.view.address, "postgres-18.shared.doze:5432");
    assert_eq!(p.view.shared_address, "");
}

/// Its daemon gone: a stack that uses it brings it back. With none up it has ended because nobody needs it, and the last
/// word stands until the record is read.
#[test]
fn an_orderly_end_does_not_read_restarting() {
    let mut w = World::new();
    w.owner.as_mut().unwrap().link.conn = Conn::Down;
    let word = |w: &World| words::look(&w.postgres().words()).word();
    assert_eq!(word(&w), "restarting");
    for s in &mut w.stacks {
        s.running = false;
    }
    assert_eq!(word(&w), "awake");
}

/// The record calls each asleep. One that ended by itself, by the engine, keeps its own word.
#[test]
fn on_the_record_one_that_ended_by_itself_is_not_asleep() {
    let mut w = World::new();
    for s in &mut w.stacks {
        s.running = false;
    }
    let owner = w.owner.as_mut().unwrap();
    owner.running = false;
    for v in Arc::make_mut(&mut owner.instances) {
        "reaped".clone_into(&mut v.state);
    }
    let mut e = crate::containers::fixtures::shared();
    for c in &mut e.known.containers {
        c.phase = doze_containers_client::control::ContainerPhase::Exited;
        c.exit_code = Some(1);
        c.stopped_by = (!c.name.contains("analytics")).then(|| "doze".into());
    }
    let all = all(Seen {
        owner: w.owner.as_ref(),
        stacks: &w.stacks,
        engine: &e.known.containers,
        folder: &|_| Folder::Project,
    });
    let word = |n: &str| words::look(&find(&all, n).unwrap().words()).word();
    assert_eq!(
        (word("postgres-18"), word("analytics")),
        ("asleep", "failed")
    );
    assert_eq!(
        find(&all, "analytics").unwrap().view.last_error,
        "It exited with code 1"
    );
}

/// Its daemon was stopped while the stacks that use it run: they say so, its row and page do too, and it can be started.
/// One that only a stack asks for has no record to act on, so nothing else is offered.
#[test]
fn one_whose_daemon_was_stopped_reads_stopped_and_can_be_started() {
    let mut w = World::new();
    let owner = w.owner.as_mut().unwrap();
    owner.running = false;
    for v in Arc::make_mut(&mut owner.instances) {
        "reaped".clone_into(&mut v.state);
    }
    for s in &mut w.stacks {
        for v in Arc::make_mut(&mut s.instances) {
            if !v.shared.is_empty() {
                STOPPED.clone_into(&mut v.state);
            }
        }
    }
    let p = page(&w.postgres(), now(), None);
    assert_eq!(p.lead, "shared · stopped · 2 stacks use it");
    assert_eq!(p.why.title, "Why it’s stopped");
    assert_eq!(p.verbs, [SharedAct::Start]);
    assert_eq!(p.menu, [SharedAct::Off, SharedAct::Reset]);
    let rows = listed(&w, (Some(Status::Stopped), Sort::default())).unwrap();
    assert!(rows.iter().any(|r| r.starts_with("postgres-18")));
    w.owner = None;
    let p = page(&w.postgres(), now(), None);
    assert_eq!(p.lead, "shared · stopped · 2 stacks use it");
    assert_eq!(p.verbs, [SharedAct::Start]);
    assert!(p.menu.is_empty(), "{:?}", p.menu);
}

#[test]
fn the_page_says_who_uses_it_why_it_is_awake_and_how_to_connect() {
    let w = World::new();
    let p = page(&w.postgres(), now(), None);
    assert_eq!(
        (p.name.as_str(), p.image.as_str()),
        ("postgres-18", "postgres:18")
    );
    assert_eq!(p.lead, "shared · awake for 3m · 2 stacks use it");
    assert_eq!(p.verbs, [SharedAct::Restart, SharedAct::Sleep]);
    assert_eq!(p.menu, [SharedAct::Off, SharedAct::Reset]);
    assert_eq!(
        p.used_sub,
        "stacks here can read and change each other’s data"
    );
    let used: Vec<_> = p
        .used
        .iter()
        .map(|u| (&*u.stack, &*u.folder, &*u.at, u.open.is_some()))
        .collect();
    assert_eq!(
        used,
        [
            // Each by the name it has for it.
            ("market", "~/Code/market", "postgres.market.doze:5432", true),
            ("shop", "~/Code/shop", "db.shop.doze:5432", true),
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
    assert_eq!(
        (p.memory.0.as_str(), p.memory.1),
        ("64 MB", "for all stacks")
    );
    assert_eq!(
        (p.conns.0.as_str(), p.conns.1),
        ("12", "all stacks together")
    );
}

/// A stack whose folder is gone uses nothing. What nobody uses stays until a person deletes it, and only that can be.
#[test]
fn one_that_no_stack_uses_can_be_deleted() {
    let w = World::new();
    let all = w.all();
    let mysql = find(&all, "mysql-8").unwrap();
    let p = page(mysql, now(), None);
    assert_eq!(p.lead, "shared · asleep · no stack uses it");
    assert!(p.used.is_empty() && p.used_sub.is_empty());
    assert_eq!(
        p.menu,
        [SharedAct::Off, SharedAct::Reset, SharedAct::Delete]
    );
    let d = delete_dialog(mysql, &loses("mysql-8"), &[]);
    assert!(d.needed && d.danger && d.default == 1);
    assert_eq!(
        read(&d),
        [
            "delete mysql-8 · no stack uses it",
            "deletes: *container shared.mysql-8, volume shared.mysql-8.data*",
            "then: a stack that asks for mysql-8 again gets a new, empty one",
            "way back: *none.* There is no snapshot.",
            "type mysql-8",
            "From a script: doze containers rm -v mysql-8 --yes",
            "Delete mysql-8 | Cancel",
        ]
    );
    assert!(
        !delete_dialog(&w.postgres(), &loses("postgres-18"), &[]).needed,
        "not from under a stack"
    );
}

/// A folder that is there without a doze.hcl counts as a user, and a person can let go of it: a yes of its own, then the
/// question about the data. One that runs, or a project with its file, is let go of by nobody here.
#[test]
fn a_folder_without_a_doze_hcl_is_let_go_of_by_a_yes_of_its_own() {
    let w = World::new();
    let no_file = |d: &str| match d {
        "~/Code/wiki" | "~/Code/shop" => Folder::NoFile,
        _ => Folder::Project,
    };
    let all = all(Seen {
        owner: w.owner.as_ref(),
        stacks: &w.stacks,
        engine: &[],
        folder: &no_file,
    });
    let mysql = find(&all, "mysql-8").unwrap();
    let p = page(mysql, now(), None);
    assert_eq!(p.lead, "shared · asleep · 1 stack uses it");
    assert_eq!(p.used[0].note, "no doze.hcl in this folder");
    assert!(p.menu.contains(&SharedAct::Delete));
    let ask = let_go_dialog(mysql, None).unwrap();
    assert_eq!(
        read(&ask),
        [
            "delete mysql-8 · wiki still counts as using it",
            "lets go of: *~/Code/wiki*",
            "why: it has no doze.hcl now; that may be on another git branch",
            "then: if it comes back, wiki gets a new, empty mysql-8",
            "next: you are asked about what is deleted",
            "Let wiki go | Cancel",
        ]
    );
    assert_eq!(ask.default, 1);
    assert_eq!(ask.buttons[0].targets, ["shared:mysql-8", "~/Code/wiki"]);
    let plan = loses("mysql-8");
    assert!(!delete_dialog(mysql, &plan, &[]).needed, "nobody said yes");
    let d = delete_dialog(mysql, &plan, &ask.buttons[0].targets[1..]);
    assert!(d.needed);
    assert_eq!(d.title, "delete mysql-8 · it lets go of wiki");
    assert_eq!(d.buttons[0].targets, ask.buttons[0].targets);
    assert_eq!(
        d.foot,
        ["At a terminal: doze containers rm -v mysql-8, which asks the same"]
    );
    let used = find(&all, "postgres-18").unwrap();
    assert!(used.users.iter().all(|u| !u.unwritten), "shop runs");
    assert!(let_go_dialog(used, None).is_none());
}

#[test]
fn one_with_new_data_says_whom_it_waits_for() {
    let w = World {
        owner: Some(stack("shared-states")),
        stacks: vec![stack("shop-states")],
    };
    let rows = listed(&w, (None, Sort::default())).unwrap();
    let want = "postgres-12 | postgres:12 | waiting · for market";
    assert!(rows.iter().any(|r| r.starts_with(want)), "{rows:?}");
    let all = w.all();
    let p = page(find(&all, "postgres-12").unwrap(), now(), None);
    assert_eq!(p.lead, "shared · waiting · 2 stacks use it");
    assert_eq!(
        p.why.then,
        "Its data is new. It waits for market to stop its apps; then each starts again on the new data, and connections go through."
    );
}

#[test]
fn a_reset_deletes_everything_in_it_for_every_stack() {
    let w = World::new();
    let mut plan = loses("postgres-18");
    let d = reset_dialog(&w.postgres(), &plan);
    assert_eq!(
        d.agreed,
        Some(vec![
            "shared.postgres-18".to_owned(),
            "shared.postgres-18.data".to_owned()
        ])
    );
    assert_eq!(
        read(&d),
        [
            "reset postgres-18 · this deletes the data of 2 stacks",
            "deletes: *container shared.postgres-18, volume shared.postgres-18.data*",
            "with it: the data of *market* and *shop*",
            "keeps: its name, its address and its settings",
            "stops: postgres-18, for every stack connected to it",
            "then: it starts empty, and the tasks of market and shop that need it run again",
            "way back: *none.* There is no snapshot.",
            "type postgres-18",
            "From a script: doze containers reset postgres-18 --yes",
            "Reset postgres-18 | Cancel",
        ]
    );
    assert!(d.danger && d.default == 1, "Cancel is the default");
    // With something left that it writes to, nothing is promised of its data.
    plan.leaves = vec![item("folder", "/work/seed", "a folder of this machine")];
    plan.empty = false;
    let said = read(&reset_dialog(&w.postgres(), &plan));
    assert!(!said.iter().any(|l| l.starts_with("with it")), "{said:?}");
    for want in [
        "reset postgres-18 · it is not emptied",
        "leaves: folder /work/seed (a folder of this machine)",
        "then: it starts on what is left; its old data may be there",
    ] {
        assert!(said.contains(&want.to_owned()), "{said:?}");
    }
}

fn item(what: &str, name: &str, why: &str) -> doze_display::ResetItem {
    doze_display::ResetItem {
        what: what.into(),
        name: name.into(),
        bytes: 0,
        why: why.into(),
    }
}

/// What its daemon says a reset of `name` deletes.
fn loses(name: &str) -> doze_display::Reset {
    doze_display::Reset {
        deletes: vec![
            item("container", &format!("shared.{name}"), ""),
            item("volume", &format!("shared.{name}.data"), ""),
        ],
        empty: true,
        ..doze_display::Reset::default()
    }
}

#[test]
fn a_sleep_asks_only_while_it_is_in_use() {
    let w = World::new();
    let d = sleep_dialog(&w.postgres(), SharedAct::Sleep);
    assert!(d.needed && !d.danger);
    assert_eq!(
        read(&d),
        [
            "sleep postgres-18 · it is in use",
            "closes: 12 open connections",
            "used by: *market* and *shop*, both running",
            "then: it wakes again when one of them connects",
            "keeps: all data",
            "Sleep it | Cancel",
        ]
    );
    let all = w.all();
    let valkey = find(&all, "valkey-9").unwrap();
    assert!(
        !sleep_dialog(valkey, SharedAct::Sleep).needed,
        "nobody is connected"
    );
}

/// Nobody is connected to one that sets itself up, and what stops it cuts that.
#[test]
fn what_cuts_the_first_start_of_a_shared_one_asks() {
    let w = World::new();
    let all = w.all();
    let mut valkey = find(&all, "valkey-9").unwrap().clone();
    valkey.view.first_start = "at_work".into();
    for act in [SharedAct::Sleep, SharedAct::Off, SharedAct::Restart] {
        let d = sleep_dialog(&valkey, act);
        assert!(d.needed && d.buttons[d.default].cancel, "{act:?}");
        let said = read(&d).join("\n");
        assert!(
            !said.contains("in use") && !said.contains("connection"),
            "{said}"
        );
        assert!(said.contains("setting itself up"), "{said}");
    }
}

#[test]
fn turning_shared_on_or_off_moves_no_data_and_says_so() {
    let w = World::new();
    let shop = &w.stacks[1];
    let t = |shared| Turned {
        name: "db".into(),
        what: if shared { "postgres-18" } else { "postgres:18" }.into(),
        shared,
    };
    // The fixture's shop has no task: they are said only when it has one.
    assert_eq!(
        read(&turned_dialog(shop, &[t(true)])),
        [
            "db is now shared · its data does not move",
            "starts with: what the shared postgres-18 holds, for every stack that uses it",
            "keeps: shop’s old data, listed in Containers",
            "Restart the stack | Cancel",
        ]
    );
    assert_eq!(
        read(&turned_dialog(shop, &[t(false)])),
        [
            "db is now its own container · its data does not move",
            "starts with: an empty postgres:18 of shop’s own",
            "keeps: the shared one and everything in it",
            "Restart the stack | Cancel",
        ]
    );
    let mut with = shop.clone();
    let mut migrate = with.instances[0].clone();
    (migrate.name, migrate.kind) = ("migrate".into(), "task".into());
    migrate.needs = vec!["db".into()];
    Arc::make_mut(&mut with.instances).push(migrate);
    assert!(
        read(&turned_dialog(&with, &[t(true)]))
            .contains(&"then: shop’s tasks that need it run".to_owned())
    );
    assert!(!turned_dialog(shop, &[]).needed);
}

fn differs(name: &str, stacks: &[&str], settings: &[&str]) -> Differs {
    Differs::from(answered(name, stacks, settings))
}

fn answered(name: &str, stacks: &[&str], settings: &[&str]) -> DiffersView {
    DiffersView {
        instance: "db".into(),
        name: name.into(),
        why: ShareDiffers {
            projects: stacks
                .iter()
                .map(|s| ShareProject {
                    name: (*s).into(),
                    dir: format!("/code/{s}"),
                })
                .collect(),
            settings: settings.iter().map(|s| (*s).into()).collect(),
            unseen: Vec::new(),
        },
    }
}

/// A volume that the new settings do not have: it is not said that its volumes are kept, and what is not used is named.
#[test]
fn a_change_that_loses_sight_of_data_says_so() {
    let w = World::new();
    let mut one = answered("postgres-18", &["market"], &["volume \"data\""]);
    one.why.unseen = vec![UnseenVolume {
        volume: "shared.postgres-18.data".into(),
        name: "data".into(),
        path: "/data".into(),
    }];
    let d = differs_dialog(&w.stacks[1], &[one.into()], &[], &StackAction::Restart);
    let said = read(&d);
    assert!(
        said.contains(&"changes: postgres-18 is made again with shop’s settings; what was written in it outside volumes is deleted".to_owned())
            && said.contains(&"but: postgres-18 starts without what is in volume \"data\", which stays and is not used; to have it back, write volume \"data\" { path = \"/data\" }".to_owned()),
        "{said:?}"
    );
}

#[test]
fn changing_one_that_others_use_asks_and_names_the_settings() {
    let w = World::new();
    let shop = &w.stacks[1];
    let one = differs(
        "postgres-18",
        &["market"],
        &["POSTGRES_PASSWORD", "command"],
    );
    let d = differs_dialog(shop, std::slice::from_ref(&one), &[], &StackAction::Restart);
    assert!(d.needed && d.stack && d.default == 1);
    assert_eq!(
        read(&d),
        [
            "market uses postgres-18 too · change it for both?",
            "differ: *POSTGRES_PASSWORD* and *command*",
            "changes: postgres-18 is made again with shop’s settings and keeps its volumes; what was written in it outside them is deleted",
            "then: market runs on; its next start is refused until its doze.hcl says the same",
            "or: cancel, and write the settings as market has them, or give this one a name of its own, as in shared_name = \"shop-postgres-18\"",
            "From a script: doze down && doze up --last --change-shared",
            "Change it for both | Cancel",
        ]
    );
    let two = [one, differs("valkey-9", &["market", "blog"], &["command"])];
    let up = StackAction::Up(vec!["api".into(), "web".into()]);
    let d = differs_dialog(shop, &two, &[], &up);
    assert_eq!(
        d.title,
        "market and blog use postgres-18 and valkey-9 too · change them for all 3?"
    );
    // Its yes is the same start, with the change allowed.
    let b = &d.buttons[0];
    let yes = StackAction::parse(&b.verb, &b.targets).unwrap();
    let nothing = yes.runs().remove(0);
    assert_eq!(
        nothing[2..],
        ["up", "api", "web", "--change-shared-as", "[]"]
    );
    // As far as it was shown.
    let shown: Vec<DiffersView> = two.iter().map(|d| d.shown.clone()).collect();
    assert_eq!(d.shown, shown);
    let yes = yes.having_shown(&d.shown, &d.left);
    assert_eq!(
        yes,
        StackAction::ChangeShared(Box::new(up.clone()), shown.clone())
    );
    let sent = yes.runs().remove(0).pop().unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<DiffersView>>(&sent).unwrap(),
        shown
    );
}

/// Agreed to, and refused for what came since: that is said first, and the yes to it covers all of it.
#[test]
fn asked_again_it_says_what_is_new() {
    let w = World::new();
    let shop = &w.stacks[1];
    let first = answered("postgres-18", &["market"], &["command"]);
    let agreed = StackAction::ChangeShared(Box::new(StackAction::Restart), vec![first.clone()]);
    let mut now = answered("postgres-18", &["market", "rac"], &["command", "memory"]);
    now.why.unseen = vec![UnseenVolume {
        volume: "shared.postgres-18.data".into(),
        name: "data".into(),
        path: "/data".into(),
    }];
    let other = answered("valkey-9", &["rac"], &["command"]);
    let all = [now.clone().into(), other.clone().into()];
    let d = differs_dialog(shop, &all, &[], &agreed);
    assert_eq!(
        read(&d)[1..5],
        [
            "new: rac uses postgres-18 now too",
            "new: memory differs now too",
            "new: postgres-18 would lose sight of data now",
            "new: rac uses valkey-9 now too",
        ]
    );
    assert_eq!(d.shown, [now, other]);
    assert_eq!(d.buttons[0].verb, "change-shared restart");
    // Nothing is new in what was shown before.
    let d = differs_dialog(shop, &[first.into()], &[], &agreed);
    assert!(!read(&d).iter().any(|l| l.starts_with("new")));
}

/// Both at once are one question: nothing is found out only after the yes.
#[test]
fn a_change_that_also_leaves_data_behind_says_both() {
    let w = World::new();
    let one = differs("postgres-18", &["market"], &["command"]);
    let turned = Turned {
        name: "db".into(),
        what: "postgres-18".into(),
        shared: true,
    };
    let said = read(&differs_dialog(
        &w.stacks[1],
        &[one],
        &[turned],
        &StackAction::Restart,
    ));
    assert!(said.contains(&"differs: *command*".to_owned()), "{said:?}");
    assert!(
        said.contains(&"keeps: shop’s old data, listed in Containers".to_owned()),
        "{said:?}"
    );
}

/// The refusal, as the stack's page keeps it; and no value, even from a daemon that sent one.
#[test]
fn a_refusal_gives_both_ways_out_and_no_value() {
    let d = differs("postgres-18", &["market"], &["POSTGRES_PASSWORD=hunter2"]);
    assert_eq!(
        format!("{} · {}", d.refusal(), d.ways_out("shop")),
        "market uses the shared container \"postgres-18\" with other settings: POSTGRES_PASSWORD differs · write the settings as market has them, or give this one a name of its own, as in shared_name = \"shop-postgres-18\""
    );
}

#[test]
fn a_stack_leaves_what_is_shared_alone_and_says_so() {
    use doze_control::Verb;
    let w = World::new();
    assert_eq!(
        refused("postgres", Verb::Sleep),
        "postgres is shared with other stacks: sleep it in Containers"
    );
    assert_eq!(
        refused("postgres", Verb::Reset),
        "postgres is shared with other stacks: reset it in Containers"
    );
    // The unfolded view knows no state, so nothing of it is said to be awake.
    assert_eq!(left_alone(&w.stacks[0]), None);
}
